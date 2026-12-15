//! ECMAScript regular expressions, adapted from WebKit's Yarr.
//!
//! This module ports the baseline syntax accepted by
//! `Source/JavaScriptCore/yarr/YarrParser.h` plus the initial Unicode-mode
//! subset supported by the backtracking interpreter. Patterns and input are
//! UTF-16 code units. Outside Unicode mode, a surrogate is an ordinary code unit; with
//! `u` or `v`, surrogate pairs and Unicode escapes form code points and atoms consume
//! whole code points. All offsets are checked slice indices; there is no
//! unsafe code.
//!
//! Supported syntax:
//! - literals, `.`, character classes and class escapes;
//! - `^`, `$`, `\b`, `\B`;
//! - capturing and non-capturing groups, alternation;
//! - positive and negative lookahead, `(?=...)` and `(?!...)`;
//! - positive and negative lookbehind, `(?<=...)` and `(?<!...)`;
//! - scoped `i`, `m`, and `s` modifiers, such as `(?i:...)` and `(?im-s:...)`;
//! - greedy and lazy `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}`;
//! - legacy escapes, including octal/hex/control escapes and numbered
//!   backreferences;
//! - named capture groups and `\k<name>` references, including duplicate
//!   names in disjoint alternatives; `\k` remains a legacy identity escape
//!   only when the pattern declares no named capture;
//! - `d`, `g`, `i`, `m`, `s`, `u`, `v`, and `y` flags.
//!
//! Matching is bounded: one search shares `Limits::max_steps` across every
//! start position, backreference comparisons and capture resets are charged
//! per unit, and recursion is bounded by `Limits::max_stack_depth`.
//! Conservative prefilters skip start positions that cannot begin a match,
//! using a leading `^` or the first literal code point.
//!
//! Unicode mode supports surrogate-pair literals, `\u{...}` code point escapes,
//! paired `\uXXXX` surrogate escapes, code-point character classes and ranges,
//! code-point `.` and quantified atoms, code-point boundary rules for sticky and
//! global search, and Unicode property escapes. The property escape tables cover
//! every binary property of the pinned Unicode Character Database, including
//! `Any`, `ASCII`, `ASCII_Hex_Digit`, and `White_Space`, in both `\p{...}` and
//! `\P{...}` forms. Unicode Sets add nested unions, intersections, subtraction,
//! and simple folding before complement.
//!
//! Adapted from:
//! - `Source/JavaScriptCore/yarr/YarrParser.h`
//! - `Source/JavaScriptCore/yarr/YarrInterpreter.h`
//! - `Source/JavaScriptCore/yarr/YarrInterpreter.cpp`
//! - `Source/JavaScriptCore/yarr/YarrPattern.h`
//! - `Source/JavaScriptCore/yarr/YarrPattern.cpp`
//! - `Source/JavaScriptCore/yarr/Yarr.h`
//! - `Source/JavaScriptCore/yarr/YarrFlags.h`
//! - `Source/JavaScriptCore/yarr/YarrFlags.cpp`
//! - `Source/JavaScriptCore/yarr/YarrErrorCode.h`
//! - `Source/JavaScriptCore/yarr/YarrCanonicalize.h`
//! - `Source/JavaScriptCore/yarr/YarrUnicodeProperties.h`
//! - `Source/JavaScriptCore/yarr/YarrUnicodeProperties.cpp`
//! - `Source/JavaScriptCore/yarr/generateYarrUnicodePropertyTables.py`
//! - `Source/JavaScriptCore/yarr/create_regex_tables`
//!
//! at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! Original work: Copyright (c) 2026, jsc-rs contributors. Licensed under the
//! BSD 3-Clause License in `LICENSE`.
//!
//! ```text
//! Copyright (C) 2009-2020 Apple Inc. All rights reserved.
//! Copyright (C) 2009-2023 Apple Inc. All rights reserved.
//! Copyright (C) 2009-2025 Apple Inc. All rights reserved.
//! Copyright (C) 2021 Apple Inc. All rights reserved.
//! Copyright (C) 2025 Apple Inc. All rights reserved.
//! Copyright (C) 2012-2016 Apple Inc. All rights reserved.
//! Copyright (C) 2012-2018 Apple Inc. All rights reserved.
//! Copyright (C) 2010, 2013-2017 Apple Inc. All rights reserved.
//! Copyright (C) 2010 Peter Varga (pvarga@inf.u-szeged.hu), University of Szeged
//! Copyright (C) 2020 Alexey Shvayka <shvaikalesh@gmail.com>.
//! Copyright (C) 2025 Tetsuharu Ohzeki <tetsuharu.ohzeki@gmail.com>.
//! Copyright (C) 2019 Sony Interactive Entertainment Inc.
//! Copyright (C) 2017 Yusuke Suzuki <utatane.tea@gmail.com>.
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions
//! are met:
//! 1. Redistributions of source code must retain the above copyright
//!    notice, this list of conditions and the following disclaimer.
//! 2. Redistributions in binary form must reproduce the above copyright
//!    notice, this list of conditions and the following disclaimer in the
//!    documentation and/or other materials provided with the distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
//! EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
//! IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
//! PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
//! CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
//! EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
//! PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
//! PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
//! OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
//! (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
//! OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//!
//! Copyright (C) 2009-2019 Apple Inc. All rights reserved.
//! Copyright (C) 2010 Peter Varga (pvarga@inf.u-szeged.hu), University of Szeged
//! All rights reserved.
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions
//! are met:
//! 1. Redistributions of source code must retain the above copyright
//!    notice, this list of conditions and the following disclaimer.
//! 2. Redistributions in binary form must reproduce the above copyright
//!    notice, this list of conditions and the following disclaimer in the
//!    documentation and/or other materials provided with the distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY UNIVERSITY OF SZEGED ``AS IS'' AND ANY
//! EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
//! IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
//! PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL UNIVERSITY OF SZEGED OR
//! CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
//! EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
//! PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
//! PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
//! OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
//! (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
//! OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//! ```

mod emoji;
mod fold;
mod sets;

use crate::yarr_properties::{self, CASE_MAPPED_RANGES, Resolution};
use std::collections::HashSet;
use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::sync::Mutex;

mod bytecode;
mod input;
mod jit;
mod jit_codegen;
mod jit_decode;
mod prefilter;

pub use input::{Input, MAX_SEGMENTED_LENGTH, Segments};

/// The same source-size limit as `YarrParser::maxPatternSize`.
const MAX_PATTERN_SIZE: usize = 1024 * 1024;

/// `quantifyInfinite` in `Yarr.h`.
const QUANTIFY_INFINITE: usize = u32::MAX as usize;

/// Maximum nesting for parenthesized groups that still need recursive AST or
/// matcher handling. Consecutive plain capture chains do not consume this
/// budget because they are flattened into [`Node::CaptureChain`].
const MAX_NESTING: usize = 256;

/// Maximum number of flattened nested-repeat levels. Longer chains are
/// rejected explicitly instead of silently returning no match, and the bound
/// keeps the solver inside a normal test-thread stack.
const MAX_NESTED_REPEAT_LEVELS: usize = 512;

/// Flags understood by the interpreter. `has_indices` is accepted but does not
/// change matching, matching `Yarr`'s `d` flag.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Flags {
    pub has_indices: bool,
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub unicode_sets: bool,
    pub sticky: bool,
}

impl Flags {
    /// Parse a JavaScript regular expression flags string.
    pub fn parse(flags: &str) -> Result<Self, CompileError> {
        let mut parsed = Self::default();
        for ch in flags.chars() {
            let duplicate = match ch {
                'd' => std::mem::replace(&mut parsed.has_indices, true),
                'g' => std::mem::replace(&mut parsed.global, true),
                'i' => std::mem::replace(&mut parsed.ignore_case, true),
                'm' => std::mem::replace(&mut parsed.multiline, true),
                's' => std::mem::replace(&mut parsed.dot_all, true),
                'u' => std::mem::replace(&mut parsed.unicode, true),
                'y' => std::mem::replace(&mut parsed.sticky, true),
                'v' => std::mem::replace(&mut parsed.unicode_sets, true),
                _ => return Err(CompileError::InvalidRegularExpressionFlags),
            };
            if duplicate || (parsed.unicode && parsed.unicode_sets) {
                return Err(CompileError::InvalidRegularExpressionFlags);
            }
        }
        Ok(parsed)
    }
}

/// A pattern syntax error or an explicitly unsupported feature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompileError {
    PatternTooLarge,
    QuantifierOutOfOrder,
    QuantifierWithoutAtom,
    QuantifierTooLarge,
    MissingParentheses,
    ParenthesesUnmatched,
    ParenthesesTypeInvalid,
    CharacterClassUnmatched,
    CharacterClassRangeOutOfOrder,
    EscapeUnterminated,
    InvalidRegularExpressionFlags,
    InvalidUnicodeEscape,
    InvalidUnicodeEscapeSequence,
    InvalidUnicodeCodePointEscape,
    InvalidUnicodePropertyExpression,
    InvalidControlEscape,
    InvalidBackreference,
    InvalidOctalEscape,
    InvalidRange,
    InvalidClassSetCharacter,
    InvalidClassSetOperation,
    NegatedClassSetMayContainStrings,
    ClassStringDisjunctionUnmatched,
    InvalidQuantifier,
    InvalidModifier,
    UnrecognizedGroup,
    DuplicateGroupName,
    InvalidNamedBackreference,
    IncompleteQuantifier,
    UnmatchedBracket,
    Unsupported(&'static str),
}

impl CompileError {
    /// The message of the `SyntaxError` for a rejected pattern or flags,
    /// shared by literals (an early error) and the constructor.
    pub(crate) fn syntax_message(&self) -> String {
        match self {
            CompileError::PatternTooLarge => {
                "Invalid regular expression: regular expression too large".to_owned()
            }
            CompileError::QuantifierOutOfOrder => {
                "Invalid regular expression: numbers out of order in {} quantifier".to_owned()
            }
            CompileError::QuantifierWithoutAtom => {
                "Invalid regular expression: nothing to repeat".to_owned()
            }
            CompileError::QuantifierTooLarge => {
                "Invalid regular expression: number too large in {} quantifier".to_owned()
            }
            CompileError::MissingParentheses => "Invalid regular expression: missing )".to_owned(),
            CompileError::ParenthesesUnmatched => {
                "Invalid regular expression: unmatched parentheses".to_owned()
            }
            CompileError::ParenthesesTypeInvalid => {
                "Invalid regular expression: invalid group specifier name".to_owned()
            }
            CompileError::CharacterClassUnmatched => {
                "Invalid regular expression: missing terminating ] for character class".to_owned()
            }
            CompileError::CharacterClassRangeOutOfOrder => {
                "Invalid regular expression: range out of order in character class".to_owned()
            }
            CompileError::EscapeUnterminated => {
                "Invalid regular expression: \\ at end of pattern".to_owned()
            }
            CompileError::InvalidRegularExpressionFlags => {
                "Invalid flags supplied to RegExp constructor.".to_owned()
            }
            CompileError::InvalidUnicodeEscape => {
                "Invalid regular expression: invalid escaped character for Unicode pattern"
                    .to_owned()
            }
            CompileError::InvalidUnicodeEscapeSequence => {
                "Invalid regular expression: invalid Unicode \\u escape".to_owned()
            }
            CompileError::InvalidUnicodeCodePointEscape => {
                "Invalid regular expression: invalid Unicode code point \\u{} escape".to_owned()
            }
            CompileError::InvalidUnicodePropertyExpression => {
                "Invalid regular expression: invalid property expression".to_owned()
            }
            CompileError::InvalidControlEscape => {
                "Invalid regular expression: invalid \\c escape for Unicode pattern".to_owned()
            }
            CompileError::InvalidBackreference => {
                "Invalid regular expression: invalid backreference for Unicode pattern".to_owned()
            }
            CompileError::InvalidOctalEscape => {
                "Invalid regular expression: invalid octal escape for Unicode pattern".to_owned()
            }
            CompileError::InvalidClassSetCharacter
            | CompileError::InvalidClassSetOperation
            | CompileError::ClassStringDisjunctionUnmatched
            | CompileError::NegatedClassSetMayContainStrings => {
                format!("Invalid regular expression: {self}")
            }
            CompileError::InvalidRange => {
                "Invalid regular expression: invalid range in character class for Unicode pattern"
                    .to_owned()
            }
            CompileError::InvalidQuantifier => {
                "Invalid regular expression: invalid quantifier".to_owned()
            }
            CompileError::InvalidModifier => {
                "Invalid regular expression: invalid regular expression modifier".to_owned()
            }
            CompileError::UnrecognizedGroup => {
                "Invalid regular expression: unrecognized character after (?".to_owned()
            }
            CompileError::DuplicateGroupName => {
                "Invalid regular expression: duplicate group specifier name".to_owned()
            }
            CompileError::InvalidNamedBackreference => {
                "Invalid regular expression: invalid \\k<> named backreference".to_owned()
            }
            CompileError::IncompleteQuantifier => {
                "Invalid regular expression: incomplete {} quantifier for Unicode pattern"
                    .to_owned()
            }
            CompileError::UnmatchedBracket => {
                "Invalid regular expression: unmatched ] or } bracket for Unicode pattern"
                    .to_owned()
            }
            CompileError::Unsupported(feature) => {
                format!("Unsupported regular expression feature: {feature}")
            }
        }
    }
}

impl Display for CompileError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::PatternTooLarge => write!(f, "regular expression pattern is too large"),
            Self::QuantifierOutOfOrder => write!(f, "quantifier range is out of order"),
            Self::QuantifierWithoutAtom => write!(f, "quantifier without an atom"),
            Self::QuantifierTooLarge => write!(f, "quantifier minimum is too large"),
            Self::MissingParentheses => write!(f, "missing closing parenthesis"),
            Self::ParenthesesUnmatched => write!(f, "unmatched closing parenthesis"),
            Self::ParenthesesTypeInvalid => write!(f, "invalid parenthesized group"),
            Self::CharacterClassUnmatched => write!(f, "unterminated character class"),
            Self::CharacterClassRangeOutOfOrder => {
                write!(f, "character class range is out of order")
            }
            Self::EscapeUnterminated => write!(f, "unterminated escape"),
            Self::InvalidRegularExpressionFlags => write!(f, "invalid regular expression flags"),
            Self::InvalidUnicodeEscape => {
                write!(f, "invalid escaped character for Unicode pattern")
            }
            Self::InvalidUnicodeEscapeSequence => {
                write!(f, r"invalid Unicode \u escape")
            }
            Self::InvalidUnicodeCodePointEscape => {
                write!(f, r"invalid Unicode code point \u{{}} escape")
            }
            Self::InvalidUnicodePropertyExpression => {
                write!(f, "invalid property expression")
            }
            Self::InvalidControlEscape => {
                write!(f, r"invalid \c escape for Unicode pattern")
            }
            Self::InvalidBackreference => write!(f, "invalid backreference for Unicode pattern"),
            Self::InvalidOctalEscape => write!(f, "invalid octal escape for Unicode pattern"),
            Self::InvalidClassSetCharacter => write!(f, "invalid class set character"),
            Self::InvalidClassSetOperation => write!(f, "invalid operation in class set"),
            Self::NegatedClassSetMayContainStrings => {
                write!(f, "negated class set may contain strings")
            }
            Self::ClassStringDisjunctionUnmatched => {
                write!(f, "missing terminating }} for class string disjunction")
            }
            Self::InvalidRange => write!(f, "invalid range in character class for Unicode pattern"),
            Self::InvalidQuantifier => write!(f, "invalid quantifier"),
            Self::InvalidModifier => write!(f, "invalid regular expression modifier"),
            Self::UnrecognizedGroup => write!(f, "unrecognized character after (?"),
            Self::DuplicateGroupName => write!(f, "duplicate group specifier name"),
            Self::InvalidNamedBackreference => write!(f, "invalid \\k<> named backreference"),
            Self::IncompleteQuantifier => {
                write!(f, "incomplete {{}} quantifier for Unicode pattern")
            }
            Self::UnmatchedBracket => write!(f, "unmatched ] or }} bracket for Unicode pattern"),
            Self::Unsupported(feature) => {
                write!(f, "unsupported regular expression feature: {feature}")
            }
        }
    }
}

impl Error for CompileError {}

/// Runtime work or stack limit exhaustion. The limits exist so a pathological
/// pattern fails instead of consuming unbounded time or native stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MatchError {
    StepLimit,
    StackLimit,
}

impl Display for MatchError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::StepLimit => write!(f, "regular expression match step limit exceeded"),
            Self::StackLimit => write!(f, "regular expression match stack limit exceeded"),
        }
    }
}

impl Error for MatchError {}

/// Work and recursion limits for one search.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Total matcher steps, shared across every start position of a search.
    pub max_steps: u64,
    /// Maximum matcher recursion depth at one start position.
    pub max_stack_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_steps: 10_000_000,
            max_stack_depth: 4096,
        }
    }
}

/// Counters for the opt-in ARM64 JIT plan, using the pure-Rust simulator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct JitStats {
    /// Number of searches executed by the simulator.
    pub searches: u64,
    /// Searches that found a match.
    pub matches: u64,
    /// Searches that completed without a match.
    pub misses: u64,
    /// Searches stopped by the shared step budget.
    pub exhausted: u64,
    /// Searches stopped by the choice-stack budget.
    pub stack_exhausted: u64,
    /// Total work units charged, including prefix scanning.
    pub work: u64,
    /// Searches that fell back to the reference matcher.
    pub fallbacks: u64,
}

/// Which matcher actually ran for the most recent search.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub enum JitExecution {
    /// The reference tree matcher ran.
    #[default]
    Reference,
    /// The opt-in iterative bytecode matcher ran.
    Bytecode,
    /// An ARM64 plan ran in the pure-Rust simulator. No native code is
    /// generated or executed.
    ModeledArm64,
    /// Generated ARM64 bytes ran in the independent bounded decoder. No
    /// executable memory is created or invoked.
    CodegenArm64,
}

/// The compiled start-position prefilter in use for a pattern.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrefilterKind {
    /// No safe filter; every position is a candidate.
    None,
    /// Every successful path needs a `^` position.
    Start,
    /// Every successful path starts with a literal prefix.
    Literal,
    /// Every successful path consumes one of a small first-character set.
    First,
}

/// Counters for the matcher selected by each completed search.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExecutionStats {
    /// Searches executed by the simulated ARM64 plan.
    pub modeled: u64,
    /// Searches executed by the iterative bytecode matcher.
    pub bytecode: u64,
    /// Searches executed by the reference tree matcher.
    pub reference: u64,
    /// Searches executed by the checked ARM64 code generator.
    pub codegen: u64,
}

/// Counters for the checked ARM64 code generator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CodegenStats {
    /// Searches executed by the generated code.
    pub searches: u64,
    /// Searches that found a match.
    pub matches: u64,
    /// Searches that completed without a match.
    pub misses: u64,
    /// Searches stopped by the shared step budget.
    pub exhausted: u64,
    /// Searches stopped by the bounded choice-stack capacity.
    pub stack_exhausted: u64,
    /// Work units charged by the generated code itself.
    pub work: u64,
    /// Largest choice-stack byte count observed in one search.
    pub max_stack_bytes: u64,
    /// Searches that fell back because the pattern or decoder was refused.
    pub fallbacks: u64,
}

/// The subject width of a generated function.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodegenWidth {
    /// Latin-1 bytes.
    Latin1,
    /// UTF-16 code units.
    Utf16,
}

/// Public metadata for a generated ARM64 function.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CodegenSummary {
    /// Size of the generated instruction stream in bytes.
    pub code_bytes: usize,
    /// Resolved branch relocations as `(offset, target, kind)`.
    pub relocations: Vec<(usize, usize, u8)>,
    /// Subject width.
    pub width: CodegenWidth,
    /// Minimum subject units the pattern must consume.
    pub min_units: usize,
    /// Number of emitted atom checks.
    pub atoms: usize,
    /// Number of emitted optional repeat copies.
    pub choices: usize,
    /// Number of capturing groups modeled by the function.
    pub group_count: usize,
    /// Bytes in one choice-stack entry.
    pub entry_bytes: u32,
    /// Static upper bound on simultaneous choice entries.
    pub max_stack_entries: usize,
    /// Whether the generated code requires position zero.
    pub anchored_start: bool,
    /// Whether the generated code requires the end of the subject.
    pub anchored_end: bool,
}

/// Counters for the compiled start-position prefilter.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PrefilterStats {
    /// Searches that used an active prefilter.
    pub searches: u64,
    /// Start positions examined and skipped before a candidate.
    pub skipped: u64,
    /// Candidates that survived the prefilter and reached a matcher.
    pub candidates: u64,
    /// Scans stopped by the shared step budget.
    pub exhausted: u64,
}

/// Mutable counters shared by the matcher selection paths.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct PlanCounters {
    jit: JitStats,
    codegen: CodegenStats,
    last_execution: JitExecution,
    execution: ExecutionStats,
    prefilter: PrefilterStats,
}

/// Public metadata for the currently selected JIT plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JitPlanSummary {
    /// Size of the generated instruction stream in bytes.
    pub code_bytes: usize,
    /// Resolved branch and `ADR` relocations as `(offset, target, kind)`.
    pub relocations: Vec<(usize, usize, u8)>,
    /// Leading literal units used as a conservative search filter.
    pub prefix: Vec<u16>,
    /// Straight-line work estimate for one attempt. Backtracking can charge
    /// additional units for retried paths.
    pub work_per_attempt: u64,
    /// Bytes in one choice or assertion frame, including capture snapshots.
    pub choice_entry_bytes: u32,
    /// Whether the plan can only match at position zero.
    pub anchored_start: bool,
    /// Number of capturing groups modeled by the plan.
    pub group_count: usize,
    /// The compiled start-position prefilter used by the plan.
    pub prefilter: PrefilterKind,
}

/// One capture slot: `None` means the group did not participate.
pub type CaptureSlot = Option<(usize, usize)>;

/// The result of a match. `captures[0]` is the whole match; later slots are
/// the capturing groups in opening-parenthesis order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
    pub captures: Vec<CaptureSlot>,
}

impl Match {
    /// A capture by index. Index 0 is the whole match.
    pub fn capture(&self, index: usize) -> CaptureSlot {
        self.captures.get(index).copied().flatten()
    }
}

/// One named capture declaration. A name can have more than one index when
/// duplicate names appear in disjoint alternatives.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedGroup {
    pub name: Vec<u16>,
    pub indices: Vec<usize>,
}

impl NamedGroup {
    /// Return the capture slot that participated in `matched`.
    ///
    /// Duplicate declarations are only allowed in disjoint alternatives, so at
    /// most one index can hold a span for a completed match. Selection follows
    /// declaration order, which also gives the right result when a group did
    /// not participate and an earlier index stays empty.
    #[must_use]
    pub fn capture(&self, matched: &Match) -> CaptureSlot {
        self.indices
            .iter()
            .find_map(|&index| matched.capture(index))
    }
}

#[derive(Clone, Debug)]
struct CharacterClass {
    strings: Option<std::sync::Arc<sets::Strings>>,
    ranges: Vec<(u32, u32)>,
    negated: bool,
}

impl CharacterClass {
    fn matches(&self, ch: u32, ignore_case: bool, flags: Flags) -> bool {
        let target = if ignore_case && flags.unicode_sets {
            sets::fold(ch)
        } else if ignore_case {
            let unicode = flags.unicode;
            canonicalize_with(ch, unicode)
        } else {
            ch
        };
        let index = self.ranges.partition_point(|&(_, hi)| hi < target);
        let inside = self.ranges.get(index).is_some_and(|&(lo, _)| lo <= target);
        inside != self.negated
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BuiltInClass {
    Digit,
    NotDigit,
    Space,
    NotSpace,
    Word,
    NotWord,
}

impl BuiltInClass {
    fn ranges(self) -> Vec<(u32, u32)> {
        match self {
            Self::Digit => DIGIT_RANGES.to_vec(),
            Self::NotDigit => complement_ranges(&DIGIT_RANGES),
            Self::Space => SPACE_RANGES.to_vec(),
            Self::NotSpace => complement_ranges(&SPACE_RANGES),
            Self::Word => WORD_RANGES.to_vec(),
            Self::NotWord => complement_ranges(&WORD_RANGES),
        }
    }
}

/// The ranges of `\d`, `\s`, `\w` and their complements. With `u` and
/// `ignoreCase`, U+017F and U+212A are word characters because they fold to
/// `s` and `k`, so `\W` leaves them out.
fn builtin_ranges(class: BuiltInClass, ignore_case: bool, flags: Flags) -> Vec<(u32, u32)> {
    if class == BuiltInClass::NotWord && ignore_case && flags.unicode {
        let mut word = WORD_RANGES.to_vec();
        word.extend([(0x017f, 0x017f), (0x212a, 0x212a)]);
        return complement_ranges(&word);
    }
    class.ranges()
}

const MAX_CODE_POINT: u32 = 0x10_ffff;

const DIGIT_RANGES: [(u32, u32); 1] = [(b'0' as u32, b'9' as u32)];
const WORD_RANGES: [(u32, u32); 4] = [
    (b'0' as u32, b'9' as u32),
    (b'A' as u32, b'Z' as u32),
    (b'_' as u32, b'_' as u32),
    (b'a' as u32, b'z' as u32),
];
const SPACE_RANGES: [(u32, u32); 10] = [
    (0x0009, 0x000d),
    (0x0020, 0x0020),
    (0x00a0, 0x00a0),
    (0x1680, 0x1680),
    (0x2000, 0x200a),
    (0x2028, 0x2029),
    (0x202f, 0x202f),
    (0x205f, 0x205f),
    (0x3000, 0x3000),
    (0xfeff, 0xfeff),
];
const NEWLINE_RANGES: [(u32, u32); 3] = [(0x000a, 0x000a), (0x000d, 0x000d), (0x2028, 0x2029)];

fn complement_ranges(ranges: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut next = 0u32;
    for &(lo, hi) in ranges {
        if next < lo {
            out.push((next, lo - 1));
        }
        next = hi + 1;
    }
    if next <= MAX_CODE_POINT {
        out.push((next, MAX_CODE_POINT));
    }
    out
}

fn normalize_ranges(
    mut ranges: Vec<(u32, u32)>,
    ignore_case: bool,
    unicode: bool,
) -> Vec<(u32, u32)> {
    if ranges.len() == 1 && ranges[0] == (0, MAX_CODE_POINT) {
        return ranges;
    }

    if ignore_case {
        let mut canonical = Vec::new();
        for &(lo, hi) in &ranges {
            for &(case_lo, case_hi) in CASE_MAPPED_RANGES {
                let start = lo.max(case_lo);
                let end = hi.min(case_hi);
                if start > end {
                    continue;
                }
                for ch in start..=end {
                    let folded = canonicalize_with(ch, unicode);
                    if folded != ch {
                        canonical.push((folded, folded));
                    }
                }
            }
        }
        ranges.extend(canonical);
    }

    ranges.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
    for (lo, hi) in ranges {
        if let Some(last) = merged.last_mut()
            && last.1 + 1 >= lo
        {
            if hi > last.1 {
                last.1 = hi;
            }
            continue;
        }
        merged.push((lo, hi));
    }
    merged
}

fn is_line_terminator(ch: u32) -> bool {
    NEWLINE_RANGES.iter().any(|&(lo, hi)| lo <= ch && ch <= hi)
}

fn is_word_character(ch: u32) -> bool {
    WORD_RANGES.iter().any(|&(lo, hi)| lo <= ch && ch <= hi)
}

/// `Canonicalize` from ES2015 21.2.2.8.2, as generated by
/// `YarrCanonicalizeUCS2.js`. A lone surrogate has no case mapping.
fn canonicalize(ch: u32) -> u32 {
    if (0xd800..=0xdfff).contains(&ch) {
        return ch;
    }
    let Some(character) = char::from_u32(ch) else {
        return ch;
    };
    let mut upper = character.to_uppercase();
    let Some(first) = upper.next() else {
        return ch;
    };
    if upper.next().is_some() {
        return ch;
    }
    let mapped = first as u32;
    if mapped > u16::MAX as u32 || (ch >= 128 && mapped < 128) {
        return ch;
    }
    mapped
}

/// In Unicode mode `Canonicalize` is simple case folding (CaseFolding.txt
/// statuses C and S), the mapping the `v` flag uses as well.
fn canonicalize_unicode(ch: u32) -> u32 {
    sets::fold(ch)
}

fn canonicalize_with(ch: u32, unicode: bool) -> u32 {
    if unicode {
        canonicalize_unicode(ch)
    } else {
        canonicalize(ch)
    }
}

fn canonically_equivalent(a: u32, b: u32, unicode: bool) -> bool {
    a == b || canonicalize_with(a, unicode) == canonicalize_with(b, unicode)
}

fn is_high_surrogate(unit: u16) -> bool {
    (0xd800..=0xdbff).contains(&unit)
}

fn is_low_surrogate(unit: u16) -> bool {
    (0xdc00..=0xdfff).contains(&unit)
}

fn combine_surrogates(high: u16, low: u16) -> u32 {
    0x10000 + ((u32::from(high) - 0xd800) << 10) + (u32::from(low) - 0xdc00)
}

fn group_name_code_point(pattern: &[u16], index: usize) -> Option<(u32, usize)> {
    let first = *pattern.get(index)?;
    if is_high_surrogate(first) {
        let second = *pattern.get(index + 1)?;
        if is_low_surrogate(second) {
            return Some((combine_surrogates(first, second), 2));
        }
        return None;
    }
    if is_low_surrogate(first) {
        return None;
    }
    Some((u32::from(first), 1))
}

/// Decode one input code point. In Unicode mode a surrogate pair is one code
/// point; otherwise every UTF-16 code unit is its own value.
fn code_point_at(input: Input<'_>, position: usize, unicode: bool) -> Option<(u32, usize)> {
    let first = *input.get(position)?;
    if unicode {
        if position > 0 && is_low_surrogate(first) && is_high_surrogate(input[position - 1]) {
            return None;
        }
        if is_high_surrogate(first)
            && let Some(&second) = input.get(position + 1)
            && is_low_surrogate(second)
        {
            return Some((combine_surrogates(first, second), 2));
        }
    }
    Some((u32::from(first), 1))
}

fn advance_position(input: Input<'_>, position: usize, unicode: bool) -> usize {
    if unicode
        && position < input.len()
        && is_high_surrogate(input[position])
        && input
            .get(position + 1)
            .is_some_and(|&unit| is_low_surrogate(unit))
    {
        position + 2
    } else {
        position + 1
    }
}

/// Decode one input code point ending just before `position`.
fn code_point_before(input: Input<'_>, position: usize, unicode: bool) -> Option<(u32, usize)> {
    let last = *input.get(position.checked_sub(1)?)?;
    if unicode && is_low_surrogate(last) && position >= 2 && is_high_surrogate(input[position - 2])
    {
        return Some((combine_surrogates(input[position - 2], last), position - 2));
    }
    Some((u32::from(last), position - 1))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Direction {
    Forward,
    Backward,
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Char(u32),
    Any,
    Class(CharacterClass),
    Start,
    End,
    WordBoundary(bool),
    BackRef(usize),
    NamedBackReference {
        name: Vec<u16>,
    },
    NamedBackRefs(Vec<usize>),
    Lookahead {
        positive: bool,
        body: Box<Node>,
    },
    Lookbehind {
        positive: bool,
        body: Box<Node>,
    },
    ScopedModifiers {
        ignore_case: Option<bool>,
        multiline: Option<bool>,
        dot_all: Option<bool>,
        body: Box<Node>,
    },
    Group {
        index: usize,
        body: Box<Node>,
    },
    /// A run of nested plain capturing groups with no other terms between
    /// them. Every index captures the same span as the body, so the chain is
    /// flat instead of a stack of `Group` nodes.
    CaptureChain {
        indices: Vec<usize>,
        body: Box<Node>,
    },
    /// A run of nested plain capturing groups where some levels are repeated.
    /// Levels are stored from innermost to outermost, so no repeated `Repeat`
    /// and `Group` stack is needed in the AST or matcher.
    NestedRepeats {
        levels: Vec<RepeatLevel>,
        body: Box<Node>,
    },
    Alt(Vec<Node>),
    Concat(Vec<Node>),
    Repeat(RepeatSpec),
}

#[derive(Clone, Debug)]
struct RepeatSpec {
    body: Box<Node>,
    min: usize,
    max: usize,
    greedy: bool,
    captures: Option<(usize, usize)>,
}

#[derive(Clone, Debug)]
struct RepeatLevel {
    // Consecutive plain groups directly inside this quantified group
    // capture the same span on each iteration. They wrap any inner repeat.
    index: usize,
    last_index: usize,
    min: usize,
    max: usize,
    greedy: bool,
    captures: Option<(usize, usize)>,
}

fn sequence(mut nodes: Vec<Node>) -> Node {
    match nodes.len() {
        0 => Node::Empty,
        1 => nodes.pop().expect("one node"),
        _ => Node::Concat(nodes),
    }
}

fn repeat_node(body: Node, min: usize, max: usize, greedy: bool) -> Node {
    let captures = capture_span(&body);
    Node::Repeat(RepeatSpec {
        body: Box::new(body),
        min,
        max,
        greedy,
        captures,
    })
}

fn materialize_captures(pending: &mut Vec<usize>, current: Option<usize>, body: Node) -> Node {
    let mut indices = Vec::with_capacity(pending.len() + usize::from(current.is_some()));
    if let Some(current) = current {
        indices.push(current);
    }
    indices.extend(pending.iter().rev().copied());
    pending.clear();
    match indices.len() {
        0 => body,
        1 => Node::Group {
            index: indices[0],
            body: Box::new(body),
        },
        _ => Node::CaptureChain {
            indices,
            body: Box::new(body),
        },
    }
}

fn materialize_repeat_levels(levels: Vec<RepeatLevel>, mut body: Node) -> Node {
    for level in levels {
        let mut pending = (level.index + 1..=level.last_index).rev().collect();
        let group = materialize_captures(&mut pending, Some(level.index), body);
        body = repeat_node(group, level.min, level.max, level.greedy);
    }
    body
}

fn build_nested_repeats(levels: Vec<RepeatLevel>, body: Node) -> Node {
    let mut levels = levels;
    let mut span = capture_span(&body);
    for level in &mut levels {
        span = Some(match span {
            Some((first, last)) => (first.min(level.index), last.max(level.last_index)),
            None => (level.index, level.last_index),
        });
        level.captures = span;
    }
    Node::NestedRepeats {
        levels,
        body: Box::new(body),
    }
}

fn capture_span(node: &Node) -> Option<(usize, usize)> {
    match node {
        Node::Group { index, body } => {
            let (first, last) = capture_span(body).unwrap_or((*index, *index));
            Some(((*index).min(first), (*index).max(last)))
        }
        Node::CaptureChain { indices, body } => {
            let mut span = capture_span(body);
            for &index in indices {
                span = Some(match span {
                    Some((first, last)) => (first.min(index), last.max(index)),
                    None => (index, index),
                });
            }
            span
        }
        Node::NestedRepeats { levels, body } => {
            let mut span = capture_span(body);
            for level in levels {
                span = Some(match span {
                    Some((first, last)) => (first.min(level.index), last.max(level.last_index)),
                    None => (level.index, level.last_index),
                });
            }
            span
        }
        Node::Alt(nodes) | Node::Concat(nodes) => {
            nodes
                .iter()
                .filter_map(capture_span)
                .fold(None, |span, current| {
                    Some(match span {
                        Some((first, last)) => (first.min(current.0), last.max(current.1)),
                        None => current,
                    })
                })
        }
        Node::Repeat(repeat) => capture_span(&repeat.body),
        Node::Lookahead { body, .. }
        | Node::Lookbehind { body, .. }
        | Node::ScopedModifiers { body, .. } => capture_span(body),
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct Program {
    body: Node,
    group_count: usize,
    flags: Flags,
    named_groups: Vec<NamedGroup>,
    prefilter: prefilter::Plan,
}

/// A conservative lower bound on the consumed UTF-16 width of a node.
fn min_width(node: &Node) -> usize {
    match node {
        Node::Char(_) | Node::Any | Node::Class(_) => 1,
        Node::Empty
        | Node::Start
        | Node::End
        | Node::WordBoundary(_)
        | Node::Lookahead { .. }
        | Node::Lookbehind { .. }
        | Node::BackRef(_)
        | Node::NamedBackRefs(_) => 0,
        Node::Group { body, .. } | Node::CaptureChain { body, .. } => min_width(body),
        Node::ScopedModifiers { body, .. } => min_width(body),
        Node::NestedRepeats { .. } => 0,
        Node::Alt(alternatives) => alternatives.iter().map(min_width).min().unwrap_or(0),
        Node::Concat(nodes) => nodes
            .iter()
            .fold(0usize, |width, node| width.saturating_add(min_width(node))),
        Node::Repeat(repeat) => repeat.min.saturating_mul(min_width(&repeat.body)),
        Node::NamedBackReference { .. } => {
            unreachable!("named backreference resolved before matching")
        }
    }
}

#[derive(Clone, Debug)]
struct Parsed {
    body: Node,
    group_count: usize,
    max_backreference: usize,
    group_names: Vec<Option<Vec<u16>>>,
    named_reference_identity_escape: bool,
}

#[derive(Clone, Debug)]
enum Escaped {
    Literal(u32),
    BuiltIn(BuiltInClass),
    Property {
        ranges: Vec<(u32, u32)>,
        negated: bool,
    },
    WordBoundary(bool),
    BackReference(usize),
    NamedBackReference {
        name: Vec<u16>,
    },
}

#[derive(Clone, Debug, Default)]
struct ClassBuilder {
    ranges: Vec<(u32, u32)>,
    state: ClassState,
    pending: Option<u32>,
    unicode: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ClassState {
    #[default]
    Empty,
    Cached,
    CachedHyphen,
    AfterClass,
    AfterClassHyphen,
}

impl ClassBuilder {
    fn add_range(&mut self, lo: u32, hi: u32) {
        self.ranges.push((lo, hi));
    }

    fn add_character(&mut self, ch: u32) {
        self.ranges.push((ch, ch));
    }

    fn add_ranges(&mut self, ranges: &[(u32, u32)]) {
        self.ranges.extend_from_slice(ranges);
    }

    fn push_character(&mut self, ch: u32, hyphen_is_range: bool) -> Result<(), CompileError> {
        match self.state {
            ClassState::AfterClass => {
                if hyphen_is_range && ch == b'-' as u32 {
                    self.add_character(ch);
                    self.state = ClassState::AfterClassHyphen;
                    return Ok(());
                }
                self.pending = Some(ch);
                self.state = ClassState::Cached;
            }
            ClassState::Empty => {
                self.pending = Some(ch);
                self.state = ClassState::Cached;
            }
            ClassState::Cached => {
                if hyphen_is_range && ch == b'-' as u32 {
                    self.state = ClassState::CachedHyphen;
                    return Ok(());
                }
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
                self.pending = Some(ch);
            }
            ClassState::CachedHyphen => {
                let first = self.pending.take().expect("cached character");
                if ch < first {
                    return Err(CompileError::CharacterClassRangeOutOfOrder);
                }
                self.add_range(first, ch);
                self.state = ClassState::Empty;
            }
            ClassState::AfterClassHyphen => {
                if self.unicode {
                    return Err(CompileError::InvalidRange);
                }
                self.add_character(ch);
                self.state = ClassState::Empty;
            }
        }
        Ok(())
    }

    fn push_ranges(&mut self, ranges: &[(u32, u32)]) -> Result<(), CompileError> {
        match self.state {
            ClassState::Cached => {
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
                self.add_ranges(ranges);
                self.state = ClassState::AfterClass;
            }
            ClassState::Empty | ClassState::AfterClass => {
                self.add_ranges(ranges);
                self.state = ClassState::AfterClass;
            }
            ClassState::CachedHyphen => {
                if self.unicode {
                    return Err(CompileError::InvalidRange);
                }
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
                self.add_character(b'-' as u32);
                self.add_ranges(ranges);
                self.state = ClassState::Empty;
            }
            ClassState::AfterClassHyphen => {
                if self.unicode {
                    return Err(CompileError::InvalidRange);
                }
                self.add_ranges(ranges);
                self.state = ClassState::Empty;
            }
        }
        Ok(())
    }

    fn finish(mut self, negated: bool, ignore_case: bool, unicode: bool) -> CharacterClass {
        match self.state {
            ClassState::Cached => {
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
            }
            ClassState::CachedHyphen => {
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
                self.add_character(b'-' as u32);
            }
            _ => {}
        }
        CharacterClass {
            strings: None,
            ranges: normalize_ranges(self.ranges, ignore_case, unicode),
            negated,
        }
    }
}

struct Parser<'a> {
    pattern: &'a [u16],
    index: usize,
    flags: Flags,
    group_count: usize,
    max_backreference: usize,
    backreference_limit: usize,
    set_work: usize,
    group_names: Vec<Option<Vec<u16>>>,
    named_reference_identity_escape: bool,
    depth: usize,
    ignore_case: bool,
}

impl<'a> Parser<'a> {
    fn new(pattern: &'a [u16], flags: Flags, backreference_limit: usize) -> Self {
        Self {
            pattern,
            index: 0,
            flags,
            group_count: 0,
            max_backreference: 0,
            backreference_limit,
            set_work: 0,
            group_names: vec![None],
            named_reference_identity_escape: false,
            depth: 0,
            ignore_case: flags.ignore_case,
        }
    }

    fn parse(mut self) -> Result<Parsed, CompileError> {
        if self.pattern.len() > MAX_PATTERN_SIZE {
            return Err(CompileError::PatternTooLarge);
        }
        let body = self.parse_alternation()?;
        if self.index != self.pattern.len() {
            return Err(CompileError::ParenthesesUnmatched);
        }
        Ok(Parsed {
            body,
            group_count: self.group_count,
            max_backreference: self.max_backreference,
            group_names: self.group_names,
            named_reference_identity_escape: self.named_reference_identity_escape,
        })
    }

    fn parse_alternation(&mut self) -> Result<Node, CompileError> {
        self.parse_alternation_from(Vec::new(), false, false)
    }

    fn parse_alternation_from(
        &mut self,
        first: Vec<Node>,
        last_was_atom: bool,
        last_was_direct_lookbehind: bool,
    ) -> Result<Node, CompileError> {
        let mut alternatives = vec![self.parse_concatenation_from(
            first,
            last_was_atom,
            last_was_direct_lookbehind,
        )?];
        while self.eat(b'|') {
            alternatives.push(self.parse_concatenation()?);
        }
        if alternatives.len() == 1 {
            Ok(alternatives.pop().expect("one alternative"))
        } else {
            Ok(Node::Alt(alternatives))
        }
    }

    fn parse_concatenation(&mut self) -> Result<Node, CompileError> {
        self.parse_concatenation_from(Vec::new(), false, false)
    }

    fn parse_concatenation_from(
        &mut self,
        mut nodes: Vec<Node>,
        mut last_was_atom: bool,
        mut last_was_direct_lookbehind: bool,
    ) -> Result<Node, CompileError> {
        while let Some(ch) = self.peek() {
            let direct_lookbehind = last_was_direct_lookbehind;
            last_was_direct_lookbehind = false;
            match u8::try_from(ch).ok() {
                Some(b'|') | Some(b')') => break,
                Some(byte @ (b'*' | b'+' | b'?' | b'{')) => {
                    if let Some((min, max, greedy)) = self.take_quantifier(direct_lookbehind)? {
                        if !last_was_atom {
                            return Err(CompileError::QuantifierWithoutAtom);
                        }
                        let body = nodes.pop().expect("quantified atom");
                        nodes.push(repeat_node(body, min, max, greedy));
                        last_was_atom = false;
                    } else {
                        debug_assert_eq!(byte, b'{');
                        if self.flags.unicode {
                            return Err(CompileError::IncompleteQuantifier);
                        }
                        self.index += 1;
                        nodes.push(Node::Char(u32::from(ch)));
                        last_was_atom = true;
                    }
                }
                Some(b'}') | Some(b']') => {
                    if self.flags.unicode {
                        return Err(CompileError::UnmatchedBracket);
                    }
                    self.index += 1;
                    nodes.push(Node::Char(u32::from(ch)));
                    last_was_atom = true;
                }
                Some(b'^') => {
                    self.index += 1;
                    nodes.push(Node::Start);
                    last_was_atom = false;
                }
                Some(b'$') => {
                    self.index += 1;
                    nodes.push(Node::End);
                    last_was_atom = false;
                }
                Some(b'.') => {
                    self.index += 1;
                    nodes.push(Node::Any);
                    last_was_atom = true;
                }
                Some(b'[') => {
                    nodes.push(self.parse_character_class()?);
                    last_was_atom = true;
                }
                Some(b'\\') => {
                    self.index += 1;
                    if self.flags.unicode_sets && self.set_escape_start() {
                        let set = self.set_escape()?;
                        nodes.push(set.into_node(self.ignore_case));
                        last_was_atom = true;
                        continue;
                    }
                    let escaped = self.parse_escape(false)?;
                    let (node, atom) = match escaped {
                        Escaped::Literal(character) => (Node::Char(character), true),
                        Escaped::BuiltIn(class) => (
                            Node::Class(CharacterClass {
                                strings: None,
                                ranges: normalize_ranges(
                                    builtin_ranges(class, self.ignore_case, self.flags),
                                    self.ignore_case,
                                    self.flags.unicode,
                                ),
                                negated: false,
                            }),
                            true,
                        ),
                        Escaped::Property { ranges, negated } => (
                            Node::Class(CharacterClass {
                                strings: None,
                                ranges: normalize_ranges(
                                    ranges,
                                    self.ignore_case,
                                    self.flags.unicode,
                                ),
                                negated,
                            }),
                            true,
                        ),
                        Escaped::WordBoundary(invert) => (Node::WordBoundary(invert), false),
                        Escaped::BackReference(index) => (Node::BackRef(index), true),
                        Escaped::NamedBackReference { name } => {
                            (Node::NamedBackReference { name }, true)
                        }
                    };
                    nodes.push(node);
                    last_was_atom = atom;
                }
                Some(b'(') => {
                    let (node, direct) = self.parse_group()?;
                    nodes.push(node);
                    last_was_atom = true;
                    last_was_direct_lookbehind = direct;
                }
                _ => {
                    let code_point = self.consume_pattern_code_point();
                    nodes.push(Node::Char(code_point));
                    last_was_atom = true;
                }
            }
        }

        Ok(sequence(nodes))
    }

    fn take_quantifier(
        &mut self,
        direct_lookbehind: bool,
    ) -> Result<Option<(usize, usize, bool)>, CompileError> {
        let Some(ch) = self.peek() else {
            return Ok(None);
        };
        let Some(byte) = u8::try_from(ch).ok() else {
            return Ok(None);
        };
        let (min, max) = match byte {
            b'*' => {
                self.index += 1;
                (0, QUANTIFY_INFINITE)
            }
            b'+' => {
                self.index += 1;
                (1, QUANTIFY_INFINITE)
            }
            b'?' => {
                self.index += 1;
                (0, 1)
            }
            b'{' => {
                let saved = self.index;
                match self.try_parse_braced_quantifier()? {
                    Some(range) => range,
                    None => {
                        self.index = saved;
                        return Ok(None);
                    }
                }
            }
            _ => return Ok(None),
        };
        if direct_lookbehind {
            return Err(CompileError::InvalidQuantifier);
        }
        let greedy = !self.eat(b'?');
        Ok(Some((min, max, greedy)))
    }

    fn parse_group(&mut self) -> Result<(Node, bool), CompileError> {
        debug_assert_eq!(self.peek(), Some(b'(' as u16));
        self.index += 1;
        if self.peek() != Some(b'?' as u16) {
            return self.parse_plain_capture_chain();
        }
        if self.depth >= MAX_NESTING {
            return Err(CompileError::Unsupported("regular expression nesting"));
        }
        self.depth += 1;
        let result = self.parse_group_contents();
        self.depth -= 1;
        result
    }

    fn parse_plain_capture_chain(&mut self) -> Result<(Node, bool), CompileError> {
        let mut indices = Vec::new();
        loop {
            self.group_count += 1;
            indices.push(self.group_count);
            self.group_names.push(None);
            let next_is_plain_capture = self.peek() == Some(b'(' as u16)
                && self.pattern.get(self.index + 1) != Some(&(b'?' as u16));
            if next_is_plain_capture {
                self.index += 1;
            } else {
                break;
            }
        }

        let mut body = self.parse_alternation()?;
        let mut pending = Vec::new();
        let mut flat_levels: Vec<RepeatLevel> = Vec::new();
        let mut flat = true;
        let mut complex_levels = 0usize;

        for level in (0..indices.len()).rev() {
            self.expect(b')')?;
            let index = indices[level];

            if level == 0 {
                if !flat_levels.is_empty() {
                    if flat_levels.len() > MAX_NESTED_REPEAT_LEVELS {
                        return Err(CompileError::Unsupported("nested repeat depth"));
                    }
                    body = build_nested_repeats(flat_levels, body);
                }
                return Ok((materialize_captures(&mut pending, Some(index), body), false));
            }

            if let Some((min, max, greedy)) = self.take_quantifier(false)? {
                if flat {
                    let last_index = index + pending.len();
                    pending.clear();
                    flat_levels.push(RepeatLevel {
                        index,
                        last_index,
                        min,
                        max,
                        greedy,
                        captures: None,
                    });
                    if self.peek() == Some(b')' as u16) {
                        continue;
                    }
                    complex_levels = flat_levels.len();
                    if self.depth + complex_levels > MAX_NESTING {
                        return Err(CompileError::Unsupported("regular expression nesting"));
                    }
                    let inner = materialize_repeat_levels(std::mem::take(&mut flat_levels), body);
                    flat = false;
                    body = self.parse_alternation_from(vec![inner], false, false)?;
                    continue;
                }
                complex_levels += 1;
                if self.depth + complex_levels > MAX_NESTING {
                    return Err(CompileError::Unsupported("regular expression nesting"));
                }
                let inner = materialize_captures(&mut pending, None, body);
                let group = Node::Group {
                    index,
                    body: Box::new(inner),
                };
                let quantified = repeat_node(group, min, max, greedy);
                body = if self.peek() == Some(b')' as u16) {
                    quantified
                } else {
                    self.parse_alternation_from(vec![quantified], false, false)?
                };
                continue;
            }

            if self.peek() == Some(b')' as u16) {
                pending.push(index);
                continue;
            }

            if flat {
                complex_levels = flat_levels.len() + 1;
                if self.depth + complex_levels > MAX_NESTING {
                    return Err(CompileError::Unsupported("regular expression nesting"));
                }
                let inner = materialize_repeat_levels(std::mem::take(&mut flat_levels), body);
                let node = materialize_captures(&mut pending, Some(index), inner);
                flat = false;
                body = self.parse_alternation_from(vec![node], true, false)?;
                continue;
            }

            complex_levels += 1;
            if self.depth + complex_levels > MAX_NESTING {
                return Err(CompileError::Unsupported("regular expression nesting"));
            }
            let node = materialize_captures(&mut pending, Some(index), body);
            body = self.parse_alternation_from(vec![node], true, false)?;
        }
        unreachable!("capture chain always has at least one level")
    }

    fn parse_group_contents(&mut self) -> Result<(Node, bool), CompileError> {
        debug_assert_eq!(self.peek(), Some(b'?' as u16));
        self.index += 1;
        match self.peek().and_then(|ch| u8::try_from(ch).ok()) {
            Some(b':') => {
                self.index += 1;
                let body = self.parse_alternation()?;
                self.expect(b')')?;
                Ok((body, false))
            }
            Some(b'=') | Some(b'!') => {
                let positive = self.peek() == Some(b'=' as u16);
                self.index += 1;
                let body = self.parse_alternation()?;
                self.expect(b')')?;
                Ok((
                    Node::Lookahead {
                        positive,
                        body: Box::new(body),
                    },
                    // Only Annex B lets a lookahead take a quantifier.
                    self.flags.unicode || self.flags.unicode_sets,
                ))
            }
            Some(b'<') => {
                self.index += 1;
                match self.peek().and_then(|ch| u8::try_from(ch).ok()) {
                    Some(mark @ (b'=' | b'!')) => {
                        let positive = mark == b'=';
                        self.index += 1;
                        let body = self.parse_alternation()?;
                        self.expect(b')')?;
                        Ok((
                            Node::Lookbehind {
                                positive,
                                body: Box::new(body),
                            },
                            true,
                        ))
                    }
                    _ => {
                        let name = self.parse_group_name()?;
                        self.group_count += 1;
                        let index = self.group_count;
                        self.group_names.push(Some(name));
                        let body = self.parse_alternation()?;
                        self.expect(b')')?;
                        Ok((
                            Node::Group {
                                index,
                                body: Box::new(body),
                            },
                            false,
                        ))
                    }
                }
            }
            Some(b'i' | b'm' | b's' | b'-') => self.parse_scoped_modifiers(),
            _ => Err(CompileError::UnrecognizedGroup),
        }
    }

    fn parse_scoped_modifiers(&mut self) -> Result<(Node, bool), CompileError> {
        let mut add = [false; 3];
        let mut remove = [false; 3];
        let mut seen = [false; 3];

        loop {
            let Some(ch) = self.peek() else {
                return Err(CompileError::MissingParentheses);
            };
            match u8::try_from(ch).ok() {
                Some(flag @ (b'i' | b'm' | b's')) => {
                    let index = flag_index(flag);
                    if seen[index] {
                        return Err(CompileError::InvalidModifier);
                    }
                    seen[index] = true;
                    add[index] = true;
                    self.index += 1;
                }
                Some(b'-') => {
                    self.index += 1;
                    break;
                }
                Some(b':') => {
                    self.index += 1;
                    return self.finish_scoped_modifiers(add, remove);
                }
                _ => return Err(CompileError::UnrecognizedGroup),
            }
        }

        let mut removed_any = false;
        loop {
            let Some(ch) = self.peek() else {
                return Err(if add.iter().any(|&v| v) || removed_any {
                    CompileError::MissingParentheses
                } else {
                    CompileError::InvalidModifier
                });
            };
            match u8::try_from(ch).ok() {
                Some(flag @ (b'i' | b'm' | b's')) => {
                    let index = flag_index(flag);
                    if seen[index] {
                        return Err(CompileError::InvalidModifier);
                    }
                    seen[index] = true;
                    remove[index] = true;
                    removed_any = true;
                    self.index += 1;
                }
                Some(b':') => {
                    self.index += 1;
                    if !add.iter().any(|&v| v) && !removed_any {
                        return Err(CompileError::InvalidModifier);
                    }
                    return self.finish_scoped_modifiers(add, remove);
                }
                Some(b'-') => return Err(CompileError::InvalidModifier),
                _ => return Err(CompileError::UnrecognizedGroup),
            }
        }
    }

    fn finish_scoped_modifiers(
        &mut self,
        add: [bool; 3],
        remove: [bool; 3],
    ) -> Result<(Node, bool), CompileError> {
        let modifier = |index: usize| {
            if add[index] {
                Some(true)
            } else if remove[index] {
                Some(false)
            } else {
                None
            }
        };
        let ignore_case = modifier(0);
        let saved_ignore_case = self.ignore_case;
        if let Some(value) = ignore_case {
            self.ignore_case = value;
        }
        let body = self.parse_alternation();
        self.ignore_case = saved_ignore_case;
        let body = body?;
        self.expect(b')')?;
        Ok((
            Node::ScopedModifiers {
                ignore_case,
                multiline: modifier(1),
                dot_all: modifier(2),
                body: Box::new(body),
            },
            false,
        ))
    }

    fn parse_character_class(&mut self) -> Result<Node, CompileError> {
        if self.flags.unicode_sets {
            return self.parse_set();
        }
        debug_assert_eq!(self.peek(), Some(b'[' as u16));
        self.index += 1;
        let negated = self.eat(b'^');
        let mut builder = ClassBuilder {
            unicode: self.flags.unicode,
            ..ClassBuilder::default()
        };

        while let Some(ch) = self.peek() {
            match u8::try_from(ch).ok() {
                Some(b']') => {
                    self.index += 1;
                    return Ok(Node::Class(builder.finish(
                        negated,
                        self.ignore_case,
                        self.flags.unicode,
                    )));
                }
                Some(b'\\') => {
                    self.index += 1;
                    match self.parse_escape(true)? {
                        Escaped::Literal(character) => {
                            builder.push_character(character, false)?;
                        }
                        Escaped::BuiltIn(class) => builder.push_ranges(&builtin_ranges(
                            class,
                            self.ignore_case,
                            self.flags,
                        ))?,
                        Escaped::Property { ranges, negated } => {
                            if negated {
                                let complement = complement_ranges(&ranges);
                                builder.push_ranges(&complement)?;
                            } else {
                                builder.push_ranges(&ranges)?;
                            }
                        }
                        Escaped::WordBoundary(_)
                        | Escaped::BackReference(_)
                        | Escaped::NamedBackReference { .. } => {
                            unreachable!("character class escape returned a non-class value")
                        }
                    }
                }
                _ => {
                    let code_point = self.consume_pattern_code_point();
                    builder.push_character(code_point, true)?;
                }
            }
        }

        Err(CompileError::CharacterClassUnmatched)
    }

    fn parse_escape(&mut self, in_class: bool) -> Result<Escaped, CompileError> {
        let Some(ch) = self.peek() else {
            return Err(CompileError::EscapeUnterminated);
        };
        let Some(byte) = u8::try_from(ch).ok() else {
            self.index += 1;
            if self.flags.unicode && !unicode_identity_escape(ch, in_class) {
                return Err(CompileError::InvalidUnicodeEscape);
            }
            return Ok(Escaped::Literal(u32::from(ch)));
        };

        match byte {
            b'b' => {
                self.index += 1;
                if in_class {
                    Ok(Escaped::Literal(0x0008))
                } else {
                    Ok(Escaped::WordBoundary(false))
                }
            }
            b'B' => {
                self.index += 1;
                if in_class {
                    if self.flags.unicode {
                        Err(CompileError::InvalidUnicodeEscape)
                    } else {
                        Ok(Escaped::Literal(u32::from(b'B')))
                    }
                } else {
                    Ok(Escaped::WordBoundary(true))
                }
            }
            b'd' => {
                self.index += 1;
                Ok(Escaped::BuiltIn(BuiltInClass::Digit))
            }
            b'D' => {
                self.index += 1;
                Ok(Escaped::BuiltIn(BuiltInClass::NotDigit))
            }
            b's' => {
                self.index += 1;
                Ok(Escaped::BuiltIn(BuiltInClass::Space))
            }
            b'S' => {
                self.index += 1;
                Ok(Escaped::BuiltIn(BuiltInClass::NotSpace))
            }
            b'w' => {
                self.index += 1;
                Ok(Escaped::BuiltIn(BuiltInClass::Word))
            }
            b'W' => {
                self.index += 1;
                Ok(Escaped::BuiltIn(BuiltInClass::NotWord))
            }
            b'0' => {
                self.index += 1;
                if self.peek().is_some_and(is_ascii_digit) {
                    if self.flags.unicode {
                        Err(CompileError::InvalidOctalEscape)
                    } else {
                        Ok(Escaped::Literal(u32::from(self.consume_octal(2))))
                    }
                } else {
                    Ok(Escaped::Literal(0))
                }
            }
            b'1'..=b'9' => {
                if self.flags.unicode {
                    if in_class {
                        return Err(CompileError::InvalidOctalEscape);
                    }
                    let number = self.consume_number();
                    if let Ok(candidate) = usize::try_from(number)
                        && candidate <= self.backreference_limit
                    {
                        self.max_backreference = self.max_backreference.max(candidate);
                        return Ok(Escaped::BackReference(candidate));
                    }
                    return Err(CompileError::InvalidBackreference);
                }
                if !in_class {
                    let saved = self.index;
                    let number = self.consume_number();
                    if let Ok(candidate) = usize::try_from(number)
                        && candidate <= self.backreference_limit
                    {
                        self.max_backreference = self.max_backreference.max(candidate);
                        return Ok(Escaped::BackReference(candidate));
                    }
                    self.index = saved;
                }
                if self.peek().is_some_and(|next| next < b'8' as u16) {
                    Ok(Escaped::Literal(u32::from(self.consume_octal(3))))
                } else {
                    Ok(Escaped::Literal(u32::from(self.consume())))
                }
            }
            b'f' => {
                self.index += 1;
                Ok(Escaped::Literal(0x000c))
            }
            b'n' => {
                self.index += 1;
                Ok(Escaped::Literal(0x000a))
            }
            b'r' => {
                self.index += 1;
                Ok(Escaped::Literal(0x000d))
            }
            b't' => {
                self.index += 1;
                Ok(Escaped::Literal(0x0009))
            }
            b'v' => {
                self.index += 1;
                Ok(Escaped::Literal(0x000b))
            }
            b'c' => {
                let saved = self.index;
                self.index += 1;
                if let Some(control) = self.peek()
                    && let Some(code) = u8::try_from(control).ok()
                    && (code.is_ascii_alphabetic()
                        || (!self.flags.unicode
                            && in_class
                            && (code.is_ascii_digit() || code == b'_')))
                {
                    self.index += 1;
                    return Ok(Escaped::Literal(u32::from(control & 0x1f)));
                }
                self.index = saved;
                if self.flags.unicode {
                    Err(CompileError::InvalidControlEscape)
                } else {
                    Ok(Escaped::Literal(u32::from(b'\\')))
                }
            }
            b'x' => {
                self.index += 1;
                if self.flags.unicode {
                    match self.try_hex(2) {
                        Some(value) => Ok(Escaped::Literal(u32::from(value))),
                        None => Err(CompileError::InvalidUnicodeEscape),
                    }
                } else {
                    Ok(Escaped::Literal(u32::from(
                        self.try_hex(2).unwrap_or(b'x' as u16),
                    )))
                }
            }
            b'u' => {
                self.index += 1;
                if self.flags.unicode {
                    Ok(Escaped::Literal(self.parse_unicode_escape()?))
                } else {
                    Ok(Escaped::Literal(u32::from(
                        self.try_hex(4).unwrap_or(b'u' as u16),
                    )))
                }
            }
            b'p' | b'P' if self.flags.unicode => {
                let negated = byte == b'P';
                self.index += 1;
                if !self.eat(b'{') {
                    return Err(CompileError::InvalidUnicodePropertyExpression);
                }
                let ranges = match self.parse_unicode_property_expression()? {
                    Resolution::Ranges(ranges) => ranges,
                    Resolution::Invalid => {
                        return Err(CompileError::InvalidUnicodePropertyExpression);
                    }
                };
                if negated && self.ignore_case {
                    Ok(Escaped::Property {
                        ranges: normalize_ranges(complement_ranges(ranges), true, true),
                        negated: false,
                    })
                } else {
                    Ok(Escaped::Property {
                        ranges: ranges.to_vec(),
                        negated,
                    })
                }
            }
            b'k' => {
                self.index += 1;
                let after_k = self.index;
                if !in_class && self.peek() == Some(b'<' as u16) {
                    self.index += 1;
                    match self.try_parse_named_backreference_name()? {
                        Some(name) => {
                            return Ok(Escaped::NamedBackReference { name });
                        }
                        None => self.index = after_k,
                    }
                }
                // `\k` is an identity escape only when it does not begin a
                // valid `\k<GroupName>` reference. Annex B still makes that
                // escape an early error when the pattern declares any named
                // capture, so remember it for the final validation pass.
                if self.flags.unicode {
                    Err(CompileError::InvalidUnicodeEscape)
                } else {
                    self.named_reference_identity_escape = true;
                    Ok(Escaped::Literal(u32::from(b'k')))
                }
            }
            _ => {
                self.index += 1;
                if self.flags.unicode && !unicode_identity_escape(ch, in_class) {
                    return Err(CompileError::InvalidUnicodeEscape);
                }
                Ok(Escaped::Literal(u32::from(ch)))
            }
        }
    }

    /// Parse the body of `\p{...}` or `\P{...}` after the opening brace has
    /// been consumed. The expression is limited to the ASCII alphanumeric,
    /// underscore, and single `=` characters that `YarrParser` accepts.
    fn parse_unicode_property_expression(&mut self) -> Result<Resolution, CompileError> {
        let mut name = String::new();
        let mut value = String::new();
        let mut has_value = false;
        let mut invalid = false;
        loop {
            let Some(ch) = self.peek() else {
                return Err(CompileError::InvalidUnicodePropertyExpression);
            };
            self.index += 1;
            if ch == b'}' as u16 {
                break;
            }
            if ch == b'=' as u16 {
                if has_value {
                    invalid = true;
                } else {
                    has_value = true;
                }
                continue;
            }
            let Some(byte) = u8::try_from(ch).ok() else {
                invalid = true;
                continue;
            };
            if !(byte.is_ascii_alphanumeric() || byte == b'_') {
                invalid = true;
                continue;
            }
            if has_value {
                value.push(char::from(byte));
            } else {
                name.push(char::from(byte));
            }
        }
        if invalid || name.is_empty() || (has_value && value.is_empty()) {
            return Err(CompileError::InvalidUnicodePropertyExpression);
        }
        Ok(if has_value {
            yarr_properties::resolve_property_value(&name, &value)
        } else {
            yarr_properties::resolve_property(&name)
        })
    }

    fn consume_pattern_code_point(&mut self) -> u32 {
        let first = self.consume();
        if self.flags.unicode
            && is_high_surrogate(first)
            && let Some(&second) = self.pattern.get(self.index)
            && is_low_surrogate(second)
        {
            self.index += 1;
            return combine_surrogates(first, second);
        }
        u32::from(first)
    }

    /// Parse the remainder of `\u` after the `u` has been consumed.
    fn parse_unicode_escape(&mut self) -> Result<u32, CompileError> {
        if self.eat(b'{') {
            let mut value = 0u32;
            let mut digits = 0usize;
            while let Some(ch) = self.peek() {
                if ch == b'}' as u16 {
                    break;
                }
                let digit = hex_value(ch).ok_or(CompileError::InvalidUnicodeCodePointEscape)?;
                value = value
                    .checked_mul(16)
                    .and_then(|value| value.checked_add(digit))
                    .filter(|&value| value <= MAX_CODE_POINT)
                    .ok_or(CompileError::InvalidUnicodeCodePointEscape)?;
                digits += 1;
                self.index += 1;
            }
            if digits == 0 || !self.eat(b'}') {
                return Err(CompileError::InvalidUnicodeCodePointEscape);
            }
            return Ok(value);
        }

        let value = self
            .try_hex(4)
            .ok_or(CompileError::InvalidUnicodeEscapeSequence)?;
        if is_high_surrogate(value) {
            let saved = self.index;
            if self.peek() == Some(b'\\' as u16)
                && self.pattern.get(self.index + 1) == Some(&(b'u' as u16))
            {
                self.index += 2;
                if let Some(low) = self.try_hex(4)
                    && is_low_surrogate(low)
                {
                    return Ok(combine_surrogates(value, low));
                }
                self.index = saved;
            }
        }
        Ok(u32::from(value))
    }

    fn parse_group_name(&mut self) -> Result<Vec<u16>, CompileError> {
        let mut name = Vec::new();
        let mut first = true;
        loop {
            let Some(ch) = self.peek() else {
                return Err(CompileError::ParenthesesTypeInvalid);
            };
            if ch == b'>' as u16 {
                self.index += 1;
                if name.is_empty() {
                    return Err(CompileError::ParenthesesTypeInvalid);
                }
                return Ok(name);
            }
            let code_point = if ch == b'\\' as u16 {
                self.index += 1;
                if self.peek() != Some(b'u' as u16) {
                    return Err(CompileError::InvalidUnicodeEscapeSequence);
                }
                self.index += 1;
                self.parse_group_name_escape()?
            } else {
                let Some((code_point, width)) = group_name_code_point(self.pattern, self.index)
                else {
                    return Err(CompileError::ParenthesesTypeInvalid);
                };
                self.index += width;
                code_point
            };
            let Some(character) = char::from_u32(code_point) else {
                return Err(CompileError::ParenthesesTypeInvalid);
            };
            let valid = if first {
                crate::lexer::is_identifier_start(character)
            } else {
                crate::lexer::is_identifier_part(character)
            };
            if !valid {
                return Err(CompileError::ParenthesesTypeInvalid);
            }
            let mut units = [0u16; 2];
            name.extend_from_slice(character.encode_utf16(&mut units));
            first = false;
        }
    }

    /// Parse the part of a `\u` escape after the `u` inside a group name.
    ///
    /// Mirrors `YarrParser::tryConsumeUnicodeEscape` in `GroupName` context:
    /// braced escapes report `InvalidUnicodeCodePointEscape`, four-digit
    /// escapes report the `\u` escape error, and a lone surrogate is
    /// returned as its raw code unit so the caller can reject it as a name
    /// character instead of treating it as an escape syntax error.
    fn parse_group_name_escape_code_point(&mut self) -> Result<u32, CompileError> {
        if self.eat(b'{') {
            let mut value = 0u32;
            let mut digits = 0usize;
            loop {
                let Some(ch) = self.peek() else {
                    return Err(CompileError::InvalidUnicodeCodePointEscape);
                };
                if ch == b'}' as u16 {
                    break;
                }
                let Some(digit) = hex_value(ch) else {
                    return Err(CompileError::InvalidUnicodeCodePointEscape);
                };
                value = value
                    .checked_mul(16)
                    .and_then(|value| value.checked_add(digit))
                    .filter(|&value| value <= MAX_CODE_POINT)
                    .ok_or(CompileError::InvalidUnicodeCodePointEscape)?;
                digits += 1;
                self.index += 1;
            }
            if digits == 0 {
                return Err(CompileError::InvalidUnicodeCodePointEscape);
            }
            self.index += 1;
            return Ok(value);
        }

        let value = self
            .try_hex(4)
            .ok_or(CompileError::InvalidUnicodeEscapeSequence)?;
        if is_high_surrogate(value) {
            let saved = self.index;
            if self.peek() == Some(b'\\' as u16)
                && self.pattern.get(self.index + 1) == Some(&(b'u' as u16))
            {
                self.index += 2;
                if let Some(low) = self.try_hex(4)
                    && is_low_surrogate(low)
                {
                    return Ok(combine_surrogates(value, low));
                }
                self.index = saved;
            }
        }
        Ok(u32::from(value))
    }

    fn parse_group_name_escape(&mut self) -> Result<u32, CompileError> {
        let value = self.parse_group_name_escape_code_point()?;
        if (0xd800..=0xdfff).contains(&value) {
            return Err(CompileError::ParenthesesTypeInvalid);
        }
        Ok(value)
    }

    /// Consume a `GroupName` for `\k<...>` and the closing `>`.
    ///
    /// Returns `None` without consuming input when the characters after `<`
    /// are not a valid `RegExpIdentifierName` terminated by `>`. That makes
    /// the caller fall back to the legacy `\k` identity escape, matching the
    /// parser's `tryConsumeGroupName` behavior for malformed references.
    fn try_parse_named_backreference_name(&mut self) -> Result<Option<Vec<u16>>, CompileError> {
        let start = self.index;
        let mut name = Vec::new();
        let mut first = true;
        loop {
            let Some(ch) = self.peek() else {
                self.index = start;
                return Ok(None);
            };
            if ch == b'>' as u16 {
                self.index += 1;
                if name.is_empty() {
                    self.index = start;
                    return Ok(None);
                }
                return Ok(Some(name));
            }
            let code_point = if ch == b'\\' as u16 {
                self.index += 1;
                if self.peek() != Some(b'u' as u16) {
                    return Err(CompileError::InvalidUnicodeEscapeSequence);
                }
                self.index += 1;
                self.parse_group_name_escape_code_point()?
            } else {
                let Some((code_point, width)) = group_name_code_point(self.pattern, self.index)
                else {
                    self.index = start;
                    return Ok(None);
                };
                self.index += width;
                code_point
            };
            let Some(character) = char::from_u32(code_point) else {
                self.index = start;
                return Ok(None);
            };
            let valid = if first {
                crate::lexer::is_identifier_start(character)
            } else {
                crate::lexer::is_identifier_part(character)
            };
            if !valid {
                self.index = start;
                return Ok(None);
            }
            let mut units = [0u16; 2];
            name.extend_from_slice(character.encode_utf16(&mut units));
            first = false;
        }
    }

    fn try_parse_braced_quantifier(&mut self) -> Result<Option<(usize, usize)>, CompileError> {
        debug_assert_eq!(self.peek(), Some(b'{' as u16));
        self.index += 1;
        if !self.peek().is_some_and(is_ascii_digit) {
            return Ok(None);
        }

        let min = self.consume_number();
        let max = if self.eat(b',') {
            if self.peek().is_some_and(is_ascii_digit) {
                self.consume_number()
            } else {
                u64::MAX
            }
        } else {
            min
        };

        if !self.eat(b'}') {
            return Ok(None);
        }
        if min == u64::MAX {
            return Err(CompileError::QuantifierTooLarge);
        }
        if min > max {
            return Err(CompileError::QuantifierOutOfOrder);
        }

        Ok(Some((
            min.min(u32::MAX as u64) as usize,
            max.min(u32::MAX as u64) as usize,
        )))
    }

    fn consume_number(&mut self) -> u64 {
        let mut value = 0u64;
        while let Some(ch) = self.peek() {
            if !is_ascii_digit(ch) {
                break;
            }
            value = value
                .saturating_mul(10)
                .saturating_add(u64::from(ch - b'0' as u16));
            self.index += 1;
        }
        value
    }

    fn consume_octal(&mut self, mut count: usize) -> u16 {
        let mut value = 0u32;
        while count > 0 && value < 32 {
            let Some(ch) = self.peek() else {
                break;
            };
            let Some(digit) = u8::try_from(ch).ok() else {
                break;
            };
            if !(b'0'..=b'7').contains(&digit) {
                break;
            }
            value = value * 8 + u32::from(digit - b'0');
            self.index += 1;
            count -= 1;
        }
        value as u16
    }

    fn try_hex(&mut self, count: usize) -> Option<u16> {
        let saved = self.index;
        let mut value = 0u32;
        for _ in 0..count {
            let Some(ch) = self.peek() else {
                self.index = saved;
                return None;
            };
            let Some(digit) = hex_value(ch) else {
                self.index = saved;
                return None;
            };
            value = (value << 4) | digit;
            self.index += 1;
        }
        Some(value as u16)
    }

    fn expect(&mut self, ch: u8) -> Result<(), CompileError> {
        if self.eat(ch) {
            Ok(())
        } else {
            Err(CompileError::MissingParentheses)
        }
    }

    fn eat(&mut self, ch: u8) -> bool {
        if self.peek() == Some(ch as u16) {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<u16> {
        self.pattern.get(self.index).copied()
    }

    fn consume(&mut self) -> u16 {
        let ch = self.pattern[self.index];
        self.index += 1;
        ch
    }
}

fn unicode_identity_escape(ch: u16, in_class: bool) -> bool {
    let Ok(byte) = u8::try_from(ch) else {
        return false;
    };
    matches!(
        byte,
        b'^' | b'$'
            | b'\\'
            | b'.'
            | b'*'
            | b'+'
            | b'?'
            | b'('
            | b')'
            | b'['
            | b']'
            | b'{'
            | b'}'
            | b'|'
            | b'/'
    ) || (in_class && byte == b'-')
}

const fn flag_index(flag: u8) -> usize {
    match flag {
        b'i' => 0,
        b'm' => 1,
        b's' => 2,
        _ => unreachable!(),
    }
}

fn is_ascii_digit(ch: u16) -> bool {
    (b'0' as u16..=b'9' as u16).contains(&ch)
}

fn hex_value(ch: u16) -> Option<u32> {
    let byte = u8::try_from(ch).ok()?;
    match byte {
        b'0'..=b'9' => Some(u32::from(byte - b'0')),
        b'a'..=b'f' => Some(u32::from(byte - b'a') + 10),
        b'A'..=b'F' => Some(u32::from(byte - b'A') + 10),
        _ => None,
    }
}

fn collect_named_groups(group_names: &[Option<Vec<u16>>]) -> Vec<NamedGroup> {
    let mut groups: Vec<NamedGroup> = Vec::new();
    for (index, name) in group_names.iter().enumerate().skip(1) {
        let Some(name) = name else {
            continue;
        };
        if let Some(group) = groups.iter_mut().find(|group| group.name == *name) {
            group.indices.push(index);
        } else {
            groups.push(NamedGroup {
                name: name.clone(),
                indices: vec![index],
            });
        }
    }
    groups
}

fn name_ids_for_groups(
    group_names: &[Option<Vec<u16>>],
    named_groups: &[NamedGroup],
) -> Vec<Option<usize>> {
    let mut ids = vec![None; group_names.len()];
    for (id, group) in named_groups.iter().enumerate() {
        for &index in &group.indices {
            ids[index] = Some(id);
        }
    }
    ids
}

fn validate_named_groups(
    node: &Node,
    name_ids: &[Option<usize>],
) -> Result<HashSet<usize>, CompileError> {
    match node {
        Node::Group { index, body } => {
            let mut names = validate_named_groups(body, name_ids)?;
            if let Some(id) = name_ids.get(*index).copied().flatten()
                && !names.insert(id)
            {
                return Err(CompileError::DuplicateGroupName);
            }
            Ok(names)
        }
        Node::CaptureChain { indices, body } => {
            let mut names = validate_named_groups(body, name_ids)?;
            for &index in indices {
                if let Some(id) = name_ids.get(index).copied().flatten()
                    && !names.insert(id)
                {
                    return Err(CompileError::DuplicateGroupName);
                }
            }
            Ok(names)
        }
        Node::NestedRepeats { levels, body } => {
            let mut names = validate_named_groups(body, name_ids)?;
            for level in levels {
                if let Some(id) = name_ids.get(level.index).copied().flatten()
                    && !names.insert(id)
                {
                    return Err(CompileError::DuplicateGroupName);
                }
            }
            Ok(names)
        }
        Node::Alt(alternatives) => {
            let mut names = HashSet::new();
            for alternative in alternatives {
                names.extend(validate_named_groups(alternative, name_ids)?);
            }
            Ok(names)
        }
        Node::Concat(nodes) => {
            let mut names = HashSet::new();
            for node in nodes {
                let current = validate_named_groups(node, name_ids)?;
                if current.iter().any(|id| names.contains(id)) {
                    return Err(CompileError::DuplicateGroupName);
                }
                names.extend(current);
            }
            Ok(names)
        }
        Node::Repeat(repeat) => validate_named_groups(&repeat.body, name_ids),
        Node::Lookahead { body, .. }
        | Node::Lookbehind { body, .. }
        | Node::ScopedModifiers { body, .. } => validate_named_groups(body, name_ids),
        _ => Ok(HashSet::new()),
    }
}

fn resolve_named_backrefs(
    node: Node,
    named_groups: &[NamedGroup],
    unicode: bool,
) -> Result<Node, CompileError> {
    match node {
        Node::NamedBackReference { name } => {
            if named_groups.is_empty() {
                if unicode {
                    return Err(CompileError::InvalidNamedBackreference);
                }
                let mut nodes = vec![Node::Char(u32::from(b'k')), Node::Char(u32::from(b'<'))];
                nodes.extend(name.into_iter().map(|unit| Node::Char(u32::from(unit))));
                nodes.push(Node::Char(u32::from(b'>')));
                return Ok(sequence(nodes));
            }
            let Some(group) = named_groups.iter().find(|group| group.name == name) else {
                return Err(CompileError::InvalidNamedBackreference);
            };
            Ok(Node::NamedBackRefs(group.indices.clone()))
        }
        Node::Group { index, body } => Ok(Node::Group {
            index,
            body: Box::new(resolve_named_backrefs(*body, named_groups, unicode)?),
        }),
        Node::CaptureChain { indices, body } => Ok(Node::CaptureChain {
            indices,
            body: Box::new(resolve_named_backrefs(*body, named_groups, unicode)?),
        }),
        Node::NestedRepeats { levels, body } => Ok(Node::NestedRepeats {
            levels,
            body: Box::new(resolve_named_backrefs(*body, named_groups, unicode)?),
        }),
        Node::Alt(alternatives) => Ok(Node::Alt(
            alternatives
                .into_iter()
                .map(|node| resolve_named_backrefs(node, named_groups, unicode))
                .collect::<Result<_, _>>()?,
        )),
        Node::Concat(nodes) => Ok(Node::Concat(
            nodes
                .into_iter()
                .map(|node| resolve_named_backrefs(node, named_groups, unicode))
                .collect::<Result<_, _>>()?,
        )),
        Node::Repeat(mut repeat) => {
            repeat.body = Box::new(resolve_named_backrefs(*repeat.body, named_groups, unicode)?);
            Ok(Node::Repeat(repeat))
        }
        Node::Lookahead { positive, body } => Ok(Node::Lookahead {
            positive,
            body: Box::new(resolve_named_backrefs(*body, named_groups, unicode)?),
        }),
        Node::Lookbehind { positive, body } => Ok(Node::Lookbehind {
            positive,
            body: Box::new(resolve_named_backrefs(*body, named_groups, unicode)?),
        }),
        Node::ScopedModifiers {
            ignore_case,
            multiline,
            dot_all,
            body,
        } => Ok(Node::ScopedModifiers {
            ignore_case,
            multiline,
            dot_all,
            body: Box::new(resolve_named_backrefs(*body, named_groups, unicode)?),
        }),
        other => Ok(other),
    }
}

fn finalize_named_groups(
    parsed: Parsed,
    unicode: bool,
) -> Result<(Node, Vec<NamedGroup>), CompileError> {
    let named_groups = collect_named_groups(&parsed.group_names);
    if parsed.named_reference_identity_escape && !named_groups.is_empty() {
        return Err(CompileError::InvalidNamedBackreference);
    }
    let name_ids = name_ids_for_groups(&parsed.group_names, &named_groups);
    validate_named_groups(&parsed.body, &name_ids)?;
    let body = resolve_named_backrefs(parsed.body, &named_groups, unicode)?;
    Ok((body, named_groups))
}

/// A compiled legacy ECMAScript regular expression.
#[derive(Debug)]
pub struct Regex {
    program: Program,
    limits: Limits,
    /// Opt-in iterative engine. `None` means disabled or ineligible.
    bytecode: Option<bytecode::Program>,
    /// Opt-in ARM64 plan executed by the bounded simulator.
    jit: Option<jit::Plan>,
    jit_requested: bool,
    /// Opt-in checked ARM64 code generator for UTF-16 subjects.
    codegen: Option<jit_codegen::Code>,
    /// Opt-in checked ARM64 code generator for Latin-1 subjects.
    codegen_latin1: Option<jit_codegen::Code>,
    codegen_requested: bool,
    /// Mutex-based counters keep `Regex` usable across threads.
    counters: Mutex<PlanCounters>,
}

impl Clone for Regex {
    fn clone(&self) -> Self {
        let counters = *self.lock_counters();
        Self {
            program: self.program.clone(),
            limits: self.limits,
            bytecode: self.bytecode.clone(),
            jit: self.jit.clone(),
            jit_requested: self.jit_requested,
            codegen: self.codegen.clone(),
            codegen_latin1: self.codegen_latin1.clone(),
            codegen_requested: self.codegen_requested,
            counters: Mutex::new(counters),
        }
    }
}

enum CodegenSearchError {
    Limit,
    Stack,
    Decode(u64),
}

fn codegen_summary(code: &jit_codegen::Code) -> CodegenSummary {
    let summary = code.summary();
    CodegenSummary {
        code_bytes: summary.code_bytes,
        relocations: summary.relocations,
        width: match summary.unit_width {
            jit_codegen::UnitWidth::Latin1 => CodegenWidth::Latin1,
            jit_codegen::UnitWidth::Utf16 => CodegenWidth::Utf16,
        },
        min_units: summary.min_units,
        atoms: summary.atoms,
        choices: summary.choices,
        group_count: summary.group_count,
        entry_bytes: summary.entry_bytes,
        max_stack_entries: summary.max_stack_entries,
        anchored_start: summary.anchored_start,
        anchored_end: summary.anchored_end,
    }
}

impl Regex {
    /// Compile a UTF-16 pattern with a parsed flags value.
    pub fn new_utf16(pattern: &[u16], flags: Flags) -> Result<Self, CompileError> {
        if flags.unicode && flags.unicode_sets {
            return Err(CompileError::InvalidRegularExpressionFlags);
        }
        // From here on unicode selects the code-point reader, while
        // unicode_sets distinguishes the grammar and folding algorithm.
        let flags = Flags {
            unicode: flags.unicode || flags.unicode_sets,
            ..flags
        };
        let first = Parser::new(pattern, flags, usize::MAX).parse()?;
        let parsed = if first.max_backreference > first.group_count {
            Parser::new(pattern, flags, first.group_count).parse()?
        } else {
            first
        };
        let group_count = parsed.group_count;
        let (body, named_groups) = finalize_named_groups(parsed, flags.unicode)?;
        let prefilter = prefilter::Plan::compile(&body, flags);
        Ok(Self {
            program: Program {
                body,
                group_count,
                flags,
                named_groups,
                prefilter,
            },
            limits: Limits::default(),
            bytecode: None,
            jit: None,
            jit_requested: false,
            codegen: None,
            codegen_latin1: None,
            codegen_requested: false,
            counters: Mutex::new(PlanCounters::default()),
        })
    }

    /// Compile a Rust string as a UTF-16 pattern, matching how a JavaScript
    /// string stores its source.
    pub fn new(pattern: &str, flags: &str) -> Result<Self, CompileError> {
        let parsed_flags = Flags::parse(flags)?;
        let units: Vec<u16> = pattern.encode_utf16().collect();
        Self::new_utf16(&units, parsed_flags)
    }

    /// Override the work and stack limits used by this pattern.
    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Enable or disable the opt-in iterative bytecode matcher.
    ///
    /// Enabling is best-effort: patterns with constructs the bytecode compiler
    /// does not implement keep using the reference matcher. The setting does
    /// not change results, only the execution strategy.
    pub fn set_bytecode_enabled(&mut self, enabled: bool) {
        self.bytecode = enabled.then(|| bytecode::compile(&self.program)).flatten();
    }

    /// Return whether the iterative bytecode matcher is active for this
    /// pattern. It is `false` when disabled or when the pattern is ineligible.
    pub fn bytecode_ready(&self) -> bool {
        self.bytecode.is_some()
    }

    /// Return the compiled start-position prefilter kind.
    pub fn prefilter_kind(&self) -> PrefilterKind {
        self.program.prefilter.kind()
    }

    /// Enable or disable the opt-in ARM64 plan executed by the simulator.
    ///
    /// Execution uses the pure-Rust ARM64 simulator; no native code is
    /// generated or invoked. The plan takes precedence over the iterative
    /// bytecode engine when both are enabled. Ineligible patterns keep the
    /// reference matcher and count as fallbacks.
    pub fn set_jit_enabled(&mut self, enabled: bool) {
        self.jit_requested = enabled;
        self.jit = enabled.then(|| jit::compile(&self.program)).flatten();
    }

    /// Return whether a JIT plan was selected for this pattern.
    pub fn jit_ready(&self) -> bool {
        self.jit.is_some()
    }

    /// Return whether JIT execution was requested, even if no plan was
    /// selected.
    pub fn jit_requested(&self) -> bool {
        self.jit_requested
    }

    /// Enable or disable the checked ARM64 code generator.
    ///
    /// This is a separate opt-in backend from [`Self::set_jit_enabled`]. It
    /// emits real relocatable instruction bytes and executes them only through
    /// the independent bounded decoder in `jit_decode`; no executable memory
    /// is created. Alternation, bounded greedy and lazy repeats, unbounded
    /// simple stars/plus, nested bounds, word boundaries, multiline anchors
    /// and up to eight capturing groups are modeled with a bounded choice
    /// stack. Unsupported patterns and flags fall back before execution. When
    /// both backends are enabled, the code generator takes precedence.
    pub fn set_codegen_enabled(&mut self, enabled: bool) {
        self.codegen_requested = enabled;
        if enabled {
            self.codegen = jit_codegen::compile(&self.program, jit_codegen::UnitWidth::Utf16);
            self.codegen_latin1 =
                jit_codegen::compile(&self.program, jit_codegen::UnitWidth::Latin1);
        } else {
            self.codegen = None;
            self.codegen_latin1 = None;
        }
    }

    /// Return whether a UTF-16 generated function was selected.
    pub fn codegen_ready(&self) -> bool {
        self.codegen.is_some()
    }

    /// Return whether a Latin-1 generated function was selected.
    pub fn codegen_latin1_ready(&self) -> bool {
        self.codegen_latin1.is_some()
    }

    /// Return whether code generation was requested, even if refused.
    pub fn codegen_requested(&self) -> bool {
        self.codegen_requested
    }

    /// Return metadata for the selected UTF-16 generated function.
    pub fn codegen_summary(&self) -> Option<CodegenSummary> {
        self.codegen.as_ref().map(codegen_summary)
    }

    /// Return metadata for the selected Latin-1 generated function.
    pub fn codegen_latin1_summary(&self) -> Option<CodegenSummary> {
        self.codegen_latin1.as_ref().map(codegen_summary)
    }

    /// Return a snapshot of the generated-code counters.
    pub fn codegen_stats(&self) -> CodegenStats {
        self.lock_counters().codegen
    }

    /// Reset the generated-code counters.
    pub fn reset_codegen_stats(&self) {
        self.lock_counters().codegen = CodegenStats::default();
    }

    fn lock_counters(&self) -> std::sync::MutexGuard<'_, PlanCounters> {
        self.counters
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Return a snapshot of the JIT execution counters.
    pub fn jit_stats(&self) -> JitStats {
        self.lock_counters().jit
    }

    /// Reset the JIT execution counters.
    pub fn reset_jit_stats(&self) {
        self.lock_counters().jit = JitStats::default();
    }

    /// Return the matcher that ran for the most recent search.
    pub fn last_execution(&self) -> JitExecution {
        self.lock_counters().last_execution
    }

    /// Return how many searches each matcher has completed.
    pub fn execution_stats(&self) -> ExecutionStats {
        self.lock_counters().execution
    }

    /// Reset the per-matcher execution counters.
    pub fn reset_execution_stats(&self) {
        self.lock_counters().execution = ExecutionStats::default();
    }

    /// Return a snapshot of the start-position prefilter counters.
    pub fn prefilter_stats(&self) -> PrefilterStats {
        self.lock_counters().prefilter
    }

    /// Reset the start-position prefilter counters.
    pub fn reset_prefilter_stats(&self) {
        self.lock_counters().prefilter = PrefilterStats::default();
    }

    fn record_execution(&self, execution: JitExecution) {
        let mut counters = self.lock_counters();
        counters.last_execution = execution;
        match execution {
            JitExecution::ModeledArm64 => {
                counters.execution.modeled = counters.execution.modeled.saturating_add(1);
            }
            JitExecution::Bytecode => {
                counters.execution.bytecode = counters.execution.bytecode.saturating_add(1);
            }
            JitExecution::Reference => {
                counters.execution.reference = counters.execution.reference.saturating_add(1);
            }
            JitExecution::CodegenArm64 => {
                counters.execution.codegen = counters.execution.codegen.saturating_add(1);
            }
        }
    }

    fn record_prefilter(&self, skipped: u64, candidates: u64, exhausted: bool) {
        let mut counters = self.lock_counters();
        counters.prefilter.searches = counters.prefilter.searches.saturating_add(1);
        counters.prefilter.skipped = counters.prefilter.skipped.saturating_add(skipped);
        counters.prefilter.candidates = counters.prefilter.candidates.saturating_add(candidates);
        if exhausted {
            counters.prefilter.exhausted = counters.prefilter.exhausted.saturating_add(1);
        }
    }

    /// Return metadata for the selected plan, if any.
    pub fn jit_plan_summary(&self) -> Option<JitPlanSummary> {
        self.jit.as_ref().map(|plan| {
            let summary = plan.summary();
            JitPlanSummary {
                code_bytes: summary.code_bytes,
                relocations: summary.relocations,
                prefix: summary.prefix,
                work_per_attempt: summary.work_per_attempt,
                choice_entry_bytes: summary.choice_entry_bytes,
                anchored_start: summary.anchored_start,
                group_count: summary.group_count,
                prefilter: summary.prefilter,
            }
        })
    }

    pub fn group_count(&self) -> usize {
        self.program.group_count
    }

    /// Named capture declarations in declaration order. Duplicate names in
    /// disjoint alternatives share one entry with several indices.
    pub fn named_groups(&self) -> &[NamedGroup] {
        &self.program.named_groups
    }

    /// `RegExp.prototype.exec` offset selection: `last_index` is used only for
    /// global or sticky patterns; otherwise matching starts at 0.
    pub fn exec(&self, input: &[u16], last_index: usize) -> Result<Option<Match>, MatchError> {
        let start = if self.program.flags.global || self.program.flags.sticky {
            last_index
        } else {
            0
        };
        self.exec_from(input, start)
    }

    /// Execute with Javascript's `exec` semantics on a Rust string.
    pub fn exec_str(&self, input: &str, last_index: usize) -> Result<Option<Match>, MatchError> {
        let units: Vec<u16> = input.encode_utf16().collect();
        self.exec(&units, last_index)
    }

    /// Search starting at `start`. Sticky patterns try only that position.
    ///
    /// One search shares a single work budget across every start position, so
    /// a pattern that fails cheaply at many offsets cannot repeat the full
    /// backtracking allowance at each one. A conservative prefilter skips start
    /// positions where the compiled body cannot begin, without changing
    /// captures or backtracking order.
    pub fn exec_from(&self, input: &[u16], start: usize) -> Result<Option<Match>, MatchError> {
        self.exec_from_impl(Input::Flat(input), start)
            .map(|(matched, _)| matched)
    }

    /// [`Self::exec`] over a subject that may be segmented. A segmented one
    /// is read by the reference matcher, under the same limits.
    pub fn exec_input(
        &self,
        input: Input<'_>,
        last_index: usize,
    ) -> Result<Option<Match>, MatchError> {
        let start = if self.program.flags.global || self.program.flags.sticky {
            last_index
        } else {
            0
        };
        self.exec_from_impl(input, start)
            .map(|(matched, _)| matched)
    }

    fn exec_from_impl(
        &self,
        input: Input<'_>,
        start: usize,
    ) -> Result<(Option<Match>, u64), MatchError> {
        self.exec_from_with(input, start, true)
    }

    #[cfg(test)]
    fn exec_from_without_prefilter(
        &self,
        input: &[u16],
        start: usize,
    ) -> Result<Option<Match>, MatchError> {
        self.exec_from_with(Input::Flat(input), start, false)
            .map(|(matched, _)| matched)
    }

    #[cfg(test)]
    fn steps_for(&self, input: &[u16], start: usize) -> Result<(Option<Match>, u64), MatchError> {
        self.exec_from_with(Input::Flat(input), start, true)
    }

    fn exec_from_with(
        &self,
        input: Input<'_>,
        start: usize,
        use_prefilter: bool,
    ) -> Result<(Option<Match>, u64), MatchError> {
        if start > input.len() {
            return Ok((None, 0));
        }

        let sticky = self.program.flags.sticky;
        let mut steps = 0;

        if self.codegen_requested && self.codegen.is_none() {
            let mut counters = self.lock_counters();
            counters.codegen.fallbacks = counters.codegen.fallbacks.saturating_add(1);
        }
        // The compiled engines read one slice.
        let flat = match input {
            Input::Flat(units) => Some(units),
            Input::Segmented(_) => None,
        };
        if let (Some(code), Some(input)) = (&self.codegen, flat) {
            match self.search_codegen_utf16(input, start, steps, code, sticky, use_prefilter) {
                Ok((matched, used)) => {
                    self.record_execution(JitExecution::CodegenArm64);
                    return Ok((matched, used));
                }
                Err(CodegenSearchError::Limit) => {
                    self.record_execution(JitExecution::CodegenArm64);
                    return Err(MatchError::StepLimit);
                }
                Err(CodegenSearchError::Stack) => {
                    self.record_execution(JitExecution::CodegenArm64);
                    return Err(MatchError::StackLimit);
                }
                Err(CodegenSearchError::Decode(used)) => {
                    steps = used;
                }
            }
        }

        if self.jit_requested && self.jit.is_none() {
            let mut counters = self.lock_counters();
            counters.jit.fallbacks = counters.jit.fallbacks.saturating_add(1);
        }
        if let (Some(plan), Some(input)) = (&self.jit, flat) {
            let remaining = self.limits.max_steps.saturating_sub(steps);
            match plan.search(input, start, remaining, self.limits.max_stack_depth, sticky) {
                Ok(result) => {
                    steps = steps.saturating_add(result.work);
                    let active = plan.prefilter_active();
                    let mut counters = self.lock_counters();
                    counters.jit.searches = counters.jit.searches.saturating_add(1);
                    counters.jit.work = counters.jit.work.saturating_add(result.work);
                    if active {
                        counters.prefilter.searches = counters.prefilter.searches.saturating_add(1);
                        counters.prefilter.skipped = counters
                            .prefilter
                            .skipped
                            .saturating_add(result.prefilter_work);
                        counters.prefilter.candidates = counters
                            .prefilter
                            .candidates
                            .saturating_add(result.prefilter_candidates);
                        if result.prefilter_exhausted {
                            counters.prefilter.exhausted =
                                counters.prefilter.exhausted.saturating_add(1);
                        }
                    }
                    let outcome = match result.outcome {
                        jit::SearchOutcome::Match {
                            start: match_start,
                            end,
                        } => {
                            counters.jit.matches = counters.jit.matches.saturating_add(1);
                            Ok((
                                Some(Match {
                                    start: match_start,
                                    end,
                                    captures: result.captures,
                                }),
                                steps,
                            ))
                        }
                        jit::SearchOutcome::NoMatch => {
                            counters.jit.misses = counters.jit.misses.saturating_add(1);
                            Ok((None, steps))
                        }
                        jit::SearchOutcome::Exhausted => {
                            counters.jit.exhausted = counters.jit.exhausted.saturating_add(1);
                            Err(MatchError::StepLimit)
                        }
                        jit::SearchOutcome::StackExhausted => {
                            counters.jit.stack_exhausted =
                                counters.jit.stack_exhausted.saturating_add(1);
                            Err(MatchError::StackLimit)
                        }
                    };
                    counters.last_execution = JitExecution::ModeledArm64;
                    counters.execution.modeled = counters.execution.modeled.saturating_add(1);
                    return outcome;
                }
                Err((_error, used)) => {
                    // Charge the modeled work that did run before the
                    // simulator refused the plan, then fall back.
                    steps = steps.saturating_add(used);
                    let mut counters = self.lock_counters();
                    counters.jit.fallbacks = counters.jit.fallbacks.saturating_add(1);
                    counters.jit.work = counters.jit.work.saturating_add(used);
                }
            }
        }

        self.record_execution(if self.bytecode.is_some() && flat.is_some() {
            JitExecution::Bytecode
        } else {
            JitExecution::Reference
        });

        // Sticky patterns only try the requested position. The prefilter does
        // not get to move that position.
        if sticky {
            let matched = self.match_at(input, start, &mut steps)?;
            return Ok((matched, steps));
        }

        self.search_from_with_steps(input, start, steps, use_prefilter)
    }

    fn search_from_with_steps(
        &self,
        input: Input<'_>,
        start: usize,
        mut steps: u64,
        use_prefilter: bool,
    ) -> Result<(Option<Match>, u64), MatchError> {
        let unicode = self.program.flags.unicode;
        let prefilter = use_prefilter.then_some(&self.program.prefilter);
        let active = prefilter.is_some_and(|plan| plan.is_active());
        let mut skipped = 0u64;
        let mut candidates = 0u64;
        let mut exhausted = false;
        let mut position = start;
        let result = loop {
            if let Some(plan) = prefilter {
                let remaining = self.limits.max_steps.saturating_sub(steps);
                let next = plan.next_candidate(input, position, remaining, false);
                steps = steps.saturating_add(next.skipped);
                skipped = skipped.saturating_add(next.skipped);
                if next.exhausted {
                    exhausted = true;
                    break Err(MatchError::StepLimit);
                }
                let Some(candidate) = next.position else {
                    break Ok((None, steps));
                };
                position = candidate;
                if active {
                    // The candidate itself is the matcher attempt.
                    if steps >= self.limits.max_steps {
                        break Err(MatchError::StepLimit);
                    }
                    steps += 1;
                    candidates += 1;
                }
            }
            match self.match_at(input, position, &mut steps) {
                Ok(Some(matched)) => break Ok((Some(matched), steps)),
                Ok(None) => {}
                Err(error) => break Err(error),
            }
            if position == input.len() {
                break Ok((None, steps));
            }
            position = advance_position(input, position, unicode);
        };
        if active {
            self.record_prefilter(skipped, candidates, exhausted);
        }
        result
    }

    fn codegen_stack_capacity(&self, code: &jit_codegen::Code) -> usize {
        let entry_bytes = code.entry_bytes() as usize;
        let max_entries = code.max_stack_entries();
        self.limits
            .max_stack_depth
            .min(max_entries)
            .saturating_mul(entry_bytes)
    }

    fn search_codegen_utf16(
        &self,
        input: &[u16],
        start: usize,
        mut steps: u64,
        code: &jit_codegen::Code,
        sticky: bool,
        use_prefilter: bool,
    ) -> Result<(Option<Match>, u64), CodegenSearchError> {
        let prefilter = use_prefilter.then_some(&self.program.prefilter);
        let active = prefilter.is_some_and(|plan| plan.is_active());
        let mut skipped = 0u64;
        let mut candidates = 0u64;
        let mut prefilter_exhausted = false;
        let mut codegen_work = 0u64;
        let mut max_stack_bytes = 0u64;
        let stack_capacity = self.codegen_stack_capacity(code);
        let mut position = start;
        let result = loop {
            if let Some(plan) = prefilter {
                let remaining = self.limits.max_steps.saturating_sub(steps);
                let next = plan.next_candidate(Input::Flat(input), position, remaining, sticky);
                steps = steps.saturating_add(next.skipped);
                skipped = skipped.saturating_add(next.skipped);
                if next.exhausted {
                    prefilter_exhausted = true;
                    break Err(CodegenSearchError::Limit);
                }
                let Some(candidate) = next.position else {
                    break Ok((None, steps));
                };
                position = candidate;
            }
            if steps >= self.limits.max_steps {
                break Err(CodegenSearchError::Limit);
            }
            steps += 1;
            if active {
                candidates += 1;
            }
            let remaining = self.limits.max_steps.saturating_sub(steps);
            match jit_decode::execute_with_options(
                code.bytes(),
                jit_decode::Options {
                    width: code.unit_width(),
                    group_count: code.group_count(),
                    stack_capacity,
                },
                jit_decode::Subject::Utf16(input),
                position,
                remaining,
            ) {
                Ok(execution) => {
                    codegen_work = codegen_work.saturating_add(execution.work);
                    max_stack_bytes = max_stack_bytes.max(execution.stack_used as u64);
                    steps = steps.saturating_add(execution.work);
                    match execution.outcome {
                        jit_decode::Outcome::Match(end) => {
                            break Ok((
                                Some(Match {
                                    start: position,
                                    end,
                                    captures: execution.captures,
                                }),
                                steps,
                            ));
                        }
                        jit_decode::Outcome::NoMatch => {}
                        jit_decode::Outcome::Exhausted => {
                            break Err(CodegenSearchError::Limit);
                        }
                        jit_decode::Outcome::StackExhausted => {
                            break Err(CodegenSearchError::Stack);
                        }
                    }
                }
                Err(_) => break Err(CodegenSearchError::Decode(steps)),
            }
            if sticky || position == input.len() {
                break Ok((None, steps));
            }
            position += 1;
        };
        if active {
            self.record_prefilter(skipped, candidates, prefilter_exhausted);
        }
        let mut counters = self.lock_counters();
        counters.codegen.searches = counters.codegen.searches.saturating_add(1);
        counters.codegen.work = counters.codegen.work.saturating_add(codegen_work);
        counters.codegen.max_stack_bytes = counters.codegen.max_stack_bytes.max(max_stack_bytes);
        match &result {
            Ok((Some(_), _)) => {
                counters.codegen.matches = counters.codegen.matches.saturating_add(1);
            }
            Ok((None, _)) => {
                counters.codegen.misses = counters.codegen.misses.saturating_add(1);
            }
            Err(CodegenSearchError::Limit) => {
                counters.codegen.exhausted = counters.codegen.exhausted.saturating_add(1);
            }
            Err(CodegenSearchError::Stack) => {
                counters.codegen.stack_exhausted =
                    counters.codegen.stack_exhausted.saturating_add(1);
            }
            Err(CodegenSearchError::Decode(_)) => {
                counters.codegen.fallbacks = counters.codegen.fallbacks.saturating_add(1);
            }
        }
        result
    }

    fn search_codegen_latin1(
        &self,
        input: &[u8],
        start: usize,
        mut steps: u64,
        code: &jit_codegen::Code,
        sticky: bool,
    ) -> Result<(Option<Match>, u64), CodegenSearchError> {
        let prefilter = &self.program.prefilter;
        let active = prefilter.is_active();
        let mut skipped = 0u64;
        let mut candidates = 0u64;
        let mut prefilter_exhausted = false;
        let mut codegen_work = 0u64;
        let mut max_stack_bytes = 0u64;
        let stack_capacity = self.codegen_stack_capacity(code);
        let mut position = start;
        let result = loop {
            let remaining = self.limits.max_steps.saturating_sub(steps);
            let next = prefilter.next_candidate_latin1(input, position, remaining, sticky);
            steps = steps.saturating_add(next.skipped);
            skipped = skipped.saturating_add(next.skipped);
            if next.exhausted {
                prefilter_exhausted = true;
                break Err(CodegenSearchError::Limit);
            }
            let Some(candidate) = next.position else {
                break Ok((None, steps));
            };
            position = candidate;
            if steps >= self.limits.max_steps {
                break Err(CodegenSearchError::Limit);
            }
            steps += 1;
            if active {
                candidates += 1;
            }
            let remaining = self.limits.max_steps.saturating_sub(steps);
            match jit_decode::execute_with_options(
                code.bytes(),
                jit_decode::Options {
                    width: code.unit_width(),
                    group_count: code.group_count(),
                    stack_capacity,
                },
                jit_decode::Subject::Latin1(input),
                position,
                remaining,
            ) {
                Ok(execution) => {
                    codegen_work = codegen_work.saturating_add(execution.work);
                    max_stack_bytes = max_stack_bytes.max(execution.stack_used as u64);
                    steps = steps.saturating_add(execution.work);
                    match execution.outcome {
                        jit_decode::Outcome::Match(end) => {
                            break Ok((
                                Some(Match {
                                    start: position,
                                    end,
                                    captures: execution.captures,
                                }),
                                steps,
                            ));
                        }
                        jit_decode::Outcome::NoMatch => {}
                        jit_decode::Outcome::Exhausted => {
                            break Err(CodegenSearchError::Limit);
                        }
                        jit_decode::Outcome::StackExhausted => {
                            break Err(CodegenSearchError::Stack);
                        }
                    }
                }
                Err(_) => break Err(CodegenSearchError::Decode(steps)),
            }
            if sticky || position == input.len() {
                break Ok((None, steps));
            }
            position += 1;
        };
        if active {
            self.record_prefilter(skipped, candidates, prefilter_exhausted);
        }
        let mut counters = self.lock_counters();
        counters.codegen.searches = counters.codegen.searches.saturating_add(1);
        counters.codegen.work = counters.codegen.work.saturating_add(codegen_work);
        counters.codegen.max_stack_bytes = counters.codegen.max_stack_bytes.max(max_stack_bytes);
        match &result {
            Ok((Some(_), _)) => {
                counters.codegen.matches = counters.codegen.matches.saturating_add(1);
            }
            Ok((None, _)) => {
                counters.codegen.misses = counters.codegen.misses.saturating_add(1);
            }
            Err(CodegenSearchError::Limit) => {
                counters.codegen.exhausted = counters.codegen.exhausted.saturating_add(1);
            }
            Err(CodegenSearchError::Stack) => {
                counters.codegen.stack_exhausted =
                    counters.codegen.stack_exhausted.saturating_add(1);
            }
            Err(CodegenSearchError::Decode(_)) => {
                counters.codegen.fallbacks = counters.codegen.fallbacks.saturating_add(1);
            }
        }
        result
    }

    /// Search a Latin-1 subject.
    ///
    /// When the checked code generator is enabled and a Latin-1 function was
    /// selected, the subject is executed directly without widening. Otherwise
    /// it is widened to UTF-16 only after the prefilter finds a candidate; a
    /// subject with no candidate is rejected without allocating.
    pub fn exec_latin1(
        &self,
        input: &[u8],
        last_index: usize,
    ) -> Result<Option<Match>, MatchError> {
        let start = if self.program.flags.global || self.program.flags.sticky {
            last_index
        } else {
            0
        };
        if start > input.len() {
            return Ok(None);
        }
        let sticky = self.program.flags.sticky;
        if self.codegen_requested && self.codegen_latin1.is_none() {
            let mut counters = self.lock_counters();
            counters.codegen.fallbacks = counters.codegen.fallbacks.saturating_add(1);
        }
        let mut steps = 0u64;
        if let Some(code) = &self.codegen_latin1 {
            match self.search_codegen_latin1(input, start, steps, code, sticky) {
                Ok((matched, _)) => {
                    self.record_execution(JitExecution::CodegenArm64);
                    return Ok(matched);
                }
                Err(CodegenSearchError::Limit) => {
                    self.record_execution(JitExecution::CodegenArm64);
                    return Err(MatchError::StepLimit);
                }
                Err(CodegenSearchError::Stack) => {
                    self.record_execution(JitExecution::CodegenArm64);
                    return Err(MatchError::StackLimit);
                }
                Err(CodegenSearchError::Decode(used)) => {
                    steps = used;
                }
            }
        }
        self.record_execution(if self.bytecode.is_some() {
            JitExecution::Bytecode
        } else {
            JitExecution::Reference
        });
        self.search_latin1_fallback(input, start, steps, sticky)
    }

    fn search_latin1_fallback(
        &self,
        input: &[u8],
        start: usize,
        mut steps: u64,
        sticky: bool,
    ) -> Result<Option<Match>, MatchError> {
        let active = self.program.prefilter.is_active();
        let next = self.program.prefilter.next_candidate_latin1(
            input,
            start,
            self.limits.max_steps.saturating_sub(steps),
            sticky,
        );
        steps = steps.saturating_add(next.skipped);
        if next.exhausted {
            if active {
                self.record_prefilter(next.skipped, 0, true);
            }
            return Err(MatchError::StepLimit);
        }
        let Some(candidate) = next.position else {
            if active {
                self.record_prefilter(next.skipped, 0, false);
            }
            return Ok(None);
        };
        if active {
            if steps >= self.limits.max_steps {
                self.record_prefilter(next.skipped, 0, false);
                return Err(MatchError::StepLimit);
            }
            steps += 1;
        }
        let units: Vec<u16> = input.iter().map(|&byte| u16::from(byte)).collect();
        let result = if sticky {
            self.match_at(Input::Flat(&units), candidate, &mut steps)
        } else {
            self.search_from_with_steps(Input::Flat(&units), candidate, steps, false)
                .map(|(matched, _)| matched)
        };
        if active {
            self.record_prefilter(next.skipped, u64::from(active), false);
        }
        result
    }

    /// Search from the beginning, using the configured global/sticky behavior.
    pub fn find(&self, input: &[u16]) -> Result<Option<Match>, MatchError> {
        self.exec(input, 0)
    }

    /// Search a Rust string from the beginning.
    pub fn find_str(&self, input: &str) -> Result<Option<Match>, MatchError> {
        let units: Vec<u16> = input.encode_utf16().collect();
        self.find(&units)
    }

    fn match_at(
        &self,
        input: Input<'_>,
        start: usize,
        steps: &mut u64,
    ) -> Result<Option<Match>, MatchError> {
        if let (Some(bytecode), Input::Flat(input)) = (&self.bytecode, input) {
            return bytecode.match_at(input, start, steps, self.limits);
        }
        self.match_at_reference(input, start, steps)
    }

    fn match_at_reference(
        &self,
        input: Input<'_>,
        start: usize,
        steps: &mut u64,
    ) -> Result<Option<Match>, MatchError> {
        let mut limits = self.limits;
        if self.program.flags.unicode_sets {
            // Set nesting and class repetitions are iterative. Bound the
            // remaining recursive paths through groups and continuations.
            limits.max_stack_depth = limits.max_stack_depth.min(128);
        }
        let mut context = Context {
            input,
            captures: vec![None; self.program.group_count + 1],
            ignore_case: self.program.flags.ignore_case,
            multiline: self.program.flags.multiline,
            dot_all: self.program.flags.dot_all,
            steps,
            depth: 0,
            limits,
            limit_hit: None,
            nested_limit_hit: false,
            end: None,
        };

        let mut accept = |context: &mut Context<'_>, end: usize| {
            context.end = Some(end);
            true
        };
        let matched = self.program.match_node(
            &self.program.body,
            &mut context,
            start,
            Direction::Forward,
            &mut accept,
        );

        // A limit is an explicit failure even if a later continuation needed
        // no further steps: the matcher can no longer explore the remaining
        // branches, so a result is not trustworthy.
        if context.nested_limit_hit {
            return Err(MatchError::StackLimit);
        }
        if let Some(error) = context.limit_hit {
            return Err(error);
        }
        if !matched {
            return Ok(None);
        }

        let end = context.end.expect("accepted match records its end");
        context.captures[0] = Some((start, end));
        Ok(Some(Match {
            start,
            end,
            captures: context.captures,
        }))
    }
}

impl Program {
    fn match_node(
        &self,
        node: &Node,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if !context.enter() {
            return false;
        }
        if !context.step() {
            context.leave();
            return false;
        }
        let result = self.match_node_inner(node, context, position, direction, continuation);
        context.leave();
        result
    }

    fn match_node_inner(
        &self,
        node: &Node,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        match node {
            Node::Empty => continuation(context, position),
            Node::Char(expected) => {
                if let Some((actual, next)) = self.atom(context.input, position, direction)
                    && self.char_matches(*expected, actual, context.ignore_case)
                {
                    return continuation(context, next);
                }
                false
            }
            Node::Any => {
                if let Some((actual, next)) = self.atom(context.input, position, direction)
                    && (context.dot_all || !is_line_terminator(actual))
                {
                    return continuation(context, next);
                }
                false
            }
            Node::Class(class) => {
                if let Some(strings) = &class.strings {
                    return strings.match_class(
                        self,
                        class,
                        context,
                        position,
                        direction,
                        continuation,
                    );
                }
                if let Some((actual, next)) = self.atom(context.input, position, direction)
                    && class.matches(actual, context.ignore_case, self.flags)
                {
                    return continuation(context, next);
                }
                false
            }
            Node::Start => {
                let matched = if context.multiline {
                    position == 0 || is_line_terminator(u32::from(context.input[position - 1]))
                } else {
                    position == 0
                };
                matched && continuation(context, position)
            }
            Node::End => {
                let matched = if context.multiline {
                    position == context.input.len()
                        || is_line_terminator(u32::from(context.input[position]))
                } else {
                    position == context.input.len()
                };
                matched && continuation(context, position)
            }
            Node::WordBoundary(invert) => {
                let word = |unit: u16| {
                    let ch = u32::from(unit);
                    let unicode = self.flags.unicode || self.flags.unicode_sets;
                    is_word_character(if unicode && context.ignore_case {
                        sets::fold(ch)
                    } else {
                        ch
                    })
                };
                let before = position > 0 && word(context.input[position - 1]);
                let after = position < context.input.len() && word(context.input[position]);
                let boundary = before != after;
                (boundary != *invert) && continuation(context, position)
            }
            Node::BackRef(index) => {
                self.match_backreference(*index, context, position, direction, continuation)
            }
            Node::NamedBackRefs(indices) => {
                self.match_named_backrefs(indices, context, position, direction, continuation)
            }
            Node::NamedBackReference { .. } => {
                unreachable!("named backreference resolved before matching")
            }
            Node::Lookahead { positive, body } => self.match_assertion(
                body,
                context,
                position,
                Direction::Forward,
                *positive,
                continuation,
            ),
            Node::Lookbehind { positive, body } => self.match_assertion(
                body,
                context,
                position,
                Direction::Backward,
                *positive,
                continuation,
            ),
            Node::ScopedModifiers {
                ignore_case,
                multiline,
                dot_all,
                body,
            } => {
                let saved = (context.ignore_case, context.multiline, context.dot_all);
                if let Some(value) = ignore_case {
                    context.ignore_case = *value;
                }
                if let Some(value) = multiline {
                    context.multiline = *value;
                }
                if let Some(value) = dot_all {
                    context.dot_all = *value;
                }
                let scoped = (context.ignore_case, context.multiline, context.dot_all);
                let mut inner = |context: &mut Context<'_>, next: usize| {
                    context.ignore_case = saved.0;
                    context.multiline = saved.1;
                    context.dot_all = saved.2;
                    if continuation(context, next) {
                        return true;
                    }
                    context.ignore_case = scoped.0;
                    context.multiline = scoped.1;
                    context.dot_all = scoped.2;
                    false
                };
                let matched = self.match_node(body, context, position, direction, &mut inner);
                context.ignore_case = saved.0;
                context.multiline = saved.1;
                context.dot_all = saved.2;
                matched
            }
            Node::Group { index, body } => {
                self.match_group(*index, body, context, position, direction, continuation)
            }
            Node::CaptureChain { indices, body } => {
                self.match_capture_chain(indices, body, context, position, direction, continuation)
            }
            Node::NestedRepeats { levels, body } => {
                self.match_nested_repeats(levels, body, context, position, direction, continuation)
            }
            Node::Alt(alternatives) => {
                for alternative in alternatives {
                    let snapshot = context.captures.clone();
                    if self.match_node(alternative, context, position, direction, continuation) {
                        return true;
                    }
                    context.captures = snapshot;
                }
                false
            }
            Node::Concat(nodes) => {
                self.match_sequence(nodes, context, position, direction, continuation)
            }
            Node::Repeat(repeat) => {
                self.match_repeat(repeat, context, position, direction, continuation)
            }
        }
    }

    fn match_assertion(
        &self,
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        positive: bool,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let snapshot = context.captures.clone();
        // Assertions are atomic: once the body matches, later backtracking
        // cannot choose a different body path.
        let matched_body = self.match_node(body, context, position, direction, &mut |_, _| true);
        if context.limit_hit.is_some() {
            context.captures = snapshot;
            return false;
        }
        if positive {
            if !matched_body {
                context.captures = snapshot;
                return false;
            }
            if continuation(context, position) {
                return true;
            }
            context.captures = snapshot;
            false
        } else {
            // A failed body may have left captures from partial alternatives;
            // a negative assertion must not expose them.
            context.captures = snapshot.clone();
            if matched_body {
                return false;
            }
            if continuation(context, position) {
                return true;
            }
            context.captures = snapshot;
            false
        }
    }

    fn atom(
        &self,
        input: Input<'_>,
        position: usize,
        direction: Direction,
    ) -> Option<(u32, usize)> {
        match direction {
            Direction::Forward => {
                let (code_point, width) = code_point_at(input, position, self.flags.unicode)?;
                Some((code_point, position + width))
            }
            Direction::Backward => code_point_before(input, position, self.flags.unicode),
        }
    }

    fn match_sequence(
        &self,
        mut nodes: &[Node],
        context: &mut Context<'_>,
        mut position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        // Fixed-width atoms introduce no alternatives. Walk their run in
        // the current direction without reserving recursive continuations.
        if self.flags.unicode_sets {
            while let Some((node, rest)) = match direction {
                Direction::Forward => nodes.split_first(),
                Direction::Backward => nodes.split_last(),
            } {
                if !matches!(
                    node,
                    Node::Char(_) | Node::Any | Node::Class(CharacterClass { strings: None, .. })
                ) {
                    break;
                }
                if !context.step() {
                    return false;
                }
                let Some((actual, next)) = self.atom(context.input, position, direction) else {
                    return false;
                };
                if !self.single_matches(node, actual, context.ignore_case, context.dot_all) {
                    return false;
                }
                position = next;
                nodes = rest;
            }
        }
        if !context.enter() {
            return false;
        }
        if !context.step() {
            context.leave();
            return false;
        }
        let result = match direction {
            Direction::Forward => {
                if let Some((first, rest)) = nodes.split_first() {
                    self.match_node(first, context, position, direction, &mut |context, next| {
                        self.match_sequence(rest, context, next, direction, continuation)
                    })
                } else {
                    continuation(context, position)
                }
            }
            Direction::Backward => {
                if let Some((last, rest)) = nodes.split_last() {
                    self.match_node(last, context, position, direction, &mut |context, next| {
                        self.match_sequence(rest, context, next, direction, continuation)
                    })
                } else {
                    continuation(context, position)
                }
            }
        };
        context.leave();
        result
    }

    fn match_group(
        &self,
        index: usize,
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let snapshot = context.captures.clone();
        let mut inner = |context: &mut Context<'_>, next: usize| {
            let previous = context.captures[index];
            context.captures[index] = Some(match direction {
                Direction::Forward => (position, next),
                Direction::Backward => (next, position),
            });
            if continuation(context, next) {
                return true;
            }
            context.captures[index] = previous;
            false
        };
        let matched = self.match_node(body, context, position, direction, &mut inner);
        if !matched {
            context.captures = snapshot;
        }
        matched
    }

    fn match_capture_chain(
        &self,
        indices: &[usize],
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let snapshot = context.captures.clone();
        let mut inner = |context: &mut Context<'_>, next: usize| {
            let span = match direction {
                Direction::Forward => (position, next),
                Direction::Backward => (next, position),
            };
            let mut previous = Vec::with_capacity(indices.len());
            for &index in indices {
                previous.push((index, context.captures[index]));
                context.captures[index] = Some(span);
            }
            if continuation(context, next) {
                return true;
            }
            for &(index, value) in previous.iter().rev() {
                context.captures[index] = value;
            }
            false
        };
        let matched = self.match_node(body, context, position, direction, &mut inner);
        if !matched {
            context.captures = snapshot;
        }
        matched
    }

    fn match_nested_repeats(
        &self,
        levels: &[RepeatLevel],
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if levels.is_empty() {
            return self.match_node(body, context, position, direction, continuation);
        }
        if levels.len() > MAX_NESTED_REPEAT_LEVELS {
            context.nested_limit_hit = true;
            return false;
        }
        self.nested_repeat_level(
            levels,
            levels.len() - 1,
            body,
            context,
            position,
            direction,
            continuation,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn nested_repeat_level(
        &self,
        levels: &[RepeatLevel],
        level: usize,
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        self.nested_repeat_step(
            levels,
            level,
            body,
            context,
            position,
            0,
            0,
            direction,
            continuation,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn nested_repeat_step(
        &self,
        levels: &[RepeatLevel],
        level: usize,
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        count: usize,
        depth: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        const MAX_NESTED_REPEAT_DEPTH: usize = 2048;
        if depth >= MAX_NESTED_REPEAT_DEPTH {
            context.nested_limit_hit = true;
            return false;
        }
        let spec = &levels[level];
        if spec.greedy {
            if self.nested_repeat_more(
                levels,
                level,
                body,
                context,
                position,
                count,
                depth,
                direction,
                continuation,
            ) {
                return true;
            }
            if count >= spec.min {
                let snapshot = context.captures.clone();
                if continuation(context, position) {
                    return true;
                }
                context.captures = snapshot;
            }
            false
        } else {
            if count >= spec.min {
                let snapshot = context.captures.clone();
                if continuation(context, position) {
                    return true;
                }
                context.captures = snapshot;
            }
            self.nested_repeat_more(
                levels,
                level,
                body,
                context,
                position,
                count,
                depth,
                direction,
                continuation,
            )
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn nested_repeat_more(
        &self,
        levels: &[RepeatLevel],
        level: usize,
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        count: usize,
        depth: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let spec = &levels[level];
        if count >= spec.max {
            return false;
        }
        // Past the minimum an empty iteration is rejected, so one that cannot
        // consume input can only fail. Trying it anyway walks every inner
        // level again, which is cubic in the depth of the chain.
        if count >= spec.min && !self.can_consume(body, context, position, direction) {
            return false;
        }
        let snapshot = context.captures.clone();
        if !clear_captures(context, spec.captures) {
            return false;
        }
        let mut step = |context: &mut Context<'_>, next: usize| {
            if next == position && count >= spec.min {
                return false;
            }
            let span = match direction {
                Direction::Forward => (position, next),
                Direction::Backward => (next, position),
            };
            context.captures[spec.index..=spec.last_index].fill(Some(span));
            let matched = self.nested_repeat_step(
                levels,
                level,
                body,
                context,
                next,
                count + 1,
                depth + 1,
                direction,
                continuation,
            );
            if matched {
                return true;
            }
            // The whole level was cleared before entering the inner matcher.
            context.captures[spec.index..=spec.last_index].fill(None);
            false
        };
        let matched = if level == 0 {
            self.match_node(body, context, position, direction, &mut step)
        } else {
            self.nested_repeat_level(
                levels,
                level - 1,
                body,
                context,
                position,
                direction,
                &mut step,
            )
        };
        if matched {
            return true;
        }
        context.captures = snapshot;
        false
    }

    /// Whether `body` might consume input at `position`. Only the end of the
    /// input and a mismatching single-code-point atom answer no.
    fn can_consume(
        &self,
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
    ) -> bool {
        let at_end = match direction {
            Direction::Forward => position >= context.input.len(),
            Direction::Backward => position == 0,
        };
        !at_end
            && (!matches!(body, Node::Char(_) | Node::Any | Node::Class(_))
                || self.match_node(body, context, position, direction, &mut |_, _| true))
    }

    fn match_backreference(
        &self,
        index: usize,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let Some(Some((begin, end))) = context.captures.get(index).copied() else {
            return continuation(context, position);
        };
        let length = end - begin;
        if length == 0 {
            return continuation(context, position);
        }
        let input_start = match direction {
            Direction::Forward => position,
            Direction::Backward => {
                let Some(start) = position.checked_sub(length) else {
                    return false;
                };
                start
            }
        };
        let input = context.input;
        let ignore_case = context.ignore_case;
        let Some(input_end) =
            self.backreference_input_end(input, ignore_case, context, begin, end, input_start)
        else {
            return false;
        };
        if input_end != input_start + length {
            return false;
        }
        // A forward reference consumes input from `position` to `input_end`.
        // A backward reference consumes the same text to the left, so matching
        // continues at `input_start`; returning `input_end` would move back to
        // where the reference began and corrupt capture spans around it.
        let next = match direction {
            Direction::Forward => input_end,
            Direction::Backward => input_start,
        };
        continuation(context, next)
    }

    fn backreference_input_end(
        &self,
        input: Input<'_>,
        ignore_case: bool,
        context: &mut Context<'_>,
        begin: usize,
        end: usize,
        input_start: usize,
    ) -> Option<usize> {
        let length = end - begin;
        if input_start + length > input.len() {
            return None;
        }
        if self.flags.unicode {
            let mut capture_position = begin;
            let mut input_position = input_start;
            while capture_position < end {
                if !context.step() {
                    return None;
                }
                let (expected, expected_width) = code_point_at(input, capture_position, true)?;
                let (actual, actual_width) = code_point_at(input, input_position, true)?;
                let equal = if ignore_case {
                    self.char_matches(expected, actual, true)
                } else {
                    expected == actual
                };
                if !equal {
                    return None;
                }
                capture_position += expected_width;
                input_position += actual_width;
            }
            return Some(input_position);
        }

        for offset in 0..length {
            if !context.step() {
                return None;
            }
            let expected = input[begin + offset];
            let actual = input[input_start + offset];
            let equal = if ignore_case {
                canonically_equivalent(u32::from(expected), u32::from(actual), false)
            } else {
                expected == actual
            };
            if !equal {
                return None;
            }
        }
        Some(input_start + length)
    }

    fn match_named_backrefs(
        &self,
        indices: &[usize],
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let mut participated = false;
        for &index in indices {
            if context.captures.get(index).copied().flatten().is_some() {
                participated = true;
                let snapshot = context.captures.clone();
                if self.match_backreference(index, context, position, direction, continuation) {
                    return true;
                }
                context.captures = snapshot;
            }
        }
        if participated {
            false
        } else {
            continuation(context, position)
        }
    }

    fn match_repeat(
        &self,
        repeat: &RepeatSpec,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if let Node::Class(class) = repeat.body.as_ref()
            && (class.strings.is_some()
                || (self.flags.unicode_sets && direction == Direction::Backward))
        {
            return self.repeat_set(repeat, class, context, position, direction, continuation);
        }
        let snapshot = context.captures.clone();
        let matched = if direction == Direction::Forward {
            if let Some(single) =
                self.match_single(&repeat.body, context, position, continuation, repeat)
            {
                single
            } else {
                self.repeat_step(repeat, context, position, 0, direction, continuation)
            }
        } else {
            self.repeat_step(repeat, context, position, 0, direction, continuation)
        };
        if !matched {
            context.captures = snapshot;
        }
        matched
    }

    fn match_single(
        &self,
        body: &Node,
        context: &mut Context<'_>,
        position: usize,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
        repeat: &RepeatSpec,
    ) -> Option<bool> {
        if !matches!(
            body,
            Node::Char(_) | Node::Any | Node::Class(CharacterClass { strings: None, .. })
        ) {
            return None;
        }

        let mut count = 0usize;
        let mut end = position;
        let mut ends = self.flags.unicode.then(|| Vec::from([position]));
        while count < repeat.max && end < context.input.len() {
            if !context.step() {
                return Some(false);
            }
            let Some(next) = self.single_end(
                body,
                context.input,
                end,
                context.ignore_case,
                context.dot_all,
            ) else {
                break;
            };
            end = next;
            count += 1;
            if let Some(ends) = ends.as_mut() {
                ends.push(end);
            }
        }

        let candidate_end = |candidate: usize| {
            ends.as_ref()
                .map_or(position + candidate, |ends| ends[candidate])
        };
        if repeat.greedy {
            let mut candidate = count;
            loop {
                if candidate >= repeat.min
                    && self.try_single_count(candidate_end(candidate), context, continuation)
                {
                    return Some(true);
                }
                if candidate == 0 {
                    break;
                }
                candidate -= 1;
            }
        } else {
            for candidate in repeat.min..=count {
                if self.try_single_count(candidate_end(candidate), context, continuation) {
                    return Some(true);
                }
            }
        }

        Some(false)
    }

    fn try_single_count(
        &self,
        end: usize,
        context: &mut Context<'_>,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let snapshot = context.captures.clone();
        if continuation(context, end) {
            return true;
        }
        context.captures = snapshot;
        false
    }

    fn repeat_step(
        &self,
        repeat: &RepeatSpec,
        context: &mut Context<'_>,
        position: usize,
        count: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if !context.enter() {
            return false;
        }
        if !context.step() {
            context.leave();
            return false;
        }
        let result =
            self.repeat_step_inner(repeat, context, position, count, direction, continuation);
        context.leave();
        result
    }

    fn repeat_step_inner(
        &self,
        repeat: &RepeatSpec,
        context: &mut Context<'_>,
        position: usize,
        count: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if repeat.greedy {
            if count < repeat.max {
                let snapshot = context.captures.clone();
                if !clear_captures(context, repeat.captures) {
                    return false;
                }
                let mut step = |context: &mut Context<'_>, next: usize| {
                    if next == position && count >= repeat.min {
                        return false;
                    }
                    self.repeat_step(repeat, context, next, count + 1, direction, continuation)
                };
                if self.match_node(&repeat.body, context, position, direction, &mut step) {
                    return true;
                }
                context.captures = snapshot;
            }
            if count >= repeat.min {
                let snapshot = context.captures.clone();
                if continuation(context, position) {
                    return true;
                }
                context.captures = snapshot;
            }
            false
        } else {
            if count >= repeat.min {
                let snapshot = context.captures.clone();
                if continuation(context, position) {
                    return true;
                }
                context.captures = snapshot;
            }
            if count < repeat.max {
                let snapshot = context.captures.clone();
                if !clear_captures(context, repeat.captures) {
                    return false;
                }
                let mut step = |context: &mut Context<'_>, next: usize| {
                    if next == position && count >= repeat.min {
                        return false;
                    }
                    self.repeat_step(repeat, context, next, count + 1, direction, continuation)
                };
                if self.match_node(&repeat.body, context, position, direction, &mut step) {
                    return true;
                }
                context.captures = snapshot;
            }
            false
        }
    }

    fn single_end(
        &self,
        body: &Node,
        input: Input<'_>,
        position: usize,
        ignore_case: bool,
        dot_all: bool,
    ) -> Option<usize> {
        let (actual, width) = code_point_at(input, position, self.flags.unicode)?;
        self.single_matches(body, actual, ignore_case, dot_all)
            .then_some(position + width)
    }

    fn single_matches(&self, body: &Node, actual: u32, ignore_case: bool, dot_all: bool) -> bool {
        match body {
            Node::Char(expected) => self.char_matches(*expected, actual, ignore_case),
            Node::Any => dot_all || !is_line_terminator(actual),
            Node::Class(class) => class.matches(actual, ignore_case, self.flags),
            _ => unreachable!("checked single-character node"),
        }
    }

    fn char_matches(&self, expected: u32, actual: u32, ignore_case: bool) -> bool {
        if ignore_case && self.flags.unicode_sets {
            sets::fold(expected) == sets::fold(actual)
        } else if ignore_case {
            canonically_equivalent(expected, actual, self.flags.unicode)
        } else {
            expected == actual
        }
    }
}

fn clear_captures(context: &mut Context<'_>, span: Option<(usize, usize)>) -> bool {
    let Some((first, last)) = span else {
        return true;
    };
    // Charge every reset slot before touching captures so an exhausted budget
    // leaves the previous iteration's spans intact for backtracking.
    for _ in first..=last {
        if !context.step() {
            return false;
        }
    }
    context.captures[first..=last].fill(None);
    true
}

struct Context<'a> {
    input: Input<'a>,
    captures: Vec<CaptureSlot>,
    ignore_case: bool,
    multiline: bool,
    dot_all: bool,
    /// Work charged across the whole search, shared by every start position.
    steps: &'a mut u64,
    depth: usize,
    limits: Limits,
    limit_hit: Option<MatchError>,
    nested_limit_hit: bool,
    end: Option<usize>,
}

impl Context<'_> {
    fn enter(&mut self) -> bool {
        if self.depth >= self.limits.max_stack_depth {
            self.limit_hit = Some(MatchError::StackLimit);
            return false;
        }
        self.depth += 1;
        true
    }

    fn leave(&mut self) {
        debug_assert!(self.depth > 0);
        self.depth -= 1;
    }

    fn step(&mut self) -> bool {
        if *self.steps >= self.limits.max_steps {
            self.limit_hit = Some(MatchError::StepLimit);
            return false;
        }
        *self.steps += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regex(pattern: &str, flags: &str) -> Regex {
        Regex::new(pattern, flags).expect("pattern compiles")
    }

    fn exec(pattern: &str, flags: &str, input: &str) -> Option<Match> {
        regex(pattern, flags)
            .exec_str(input, 0)
            .expect("matching succeeds")
    }

    fn span(matched: &Option<Match>) -> Option<(usize, usize)> {
        matched.as_ref().map(|matched| (matched.start, matched.end))
    }

    fn matches(pattern: &str, flags: &str, input: &str) -> bool {
        exec(pattern, flags, input).is_some()
    }

    #[test]
    fn literals_and_dot() {
        assert_eq!(span(&exec("abc", "", "xxabcxx")), Some((2, 5)));
        assert_eq!(span(&exec(".", "", "\n")), None);
        assert_eq!(span(&exec("a.c", "", "a\nc")), None);
        assert_eq!(span(&exec("a.c", "s", "a\nc")), Some((0, 3)));
    }

    #[test]
    fn character_classes() {
        assert_eq!(span(&exec("[a-c]+", "", "xxabcx")), Some((2, 5)));
        assert_eq!(span(&exec("[^a-c]+", "", "abxyc")), Some((2, 4)));
        assert_eq!(span(&exec("[\\d\\s]+", "", "a 12 b")), Some((1, 5)));
        assert_eq!(span(&exec("[a\\-z]+", "", "-az")), Some((0, 3)));
        assert_eq!(span(&exec("[]", "", "anything")), None);
        assert_eq!(span(&exec("[^]", "", "x")), Some((0, 1)));
    }

    #[test]
    fn escapes() {
        assert_eq!(span(&exec("\\x41\\u0042\\cC", "", "AB\u{3}")), Some((0, 3)));
        assert_eq!(span(&exec("\\0", "", "\0")), Some((0, 1)));
        assert_eq!(span(&exec("\\101", "", "A")), Some((0, 1)));
        assert_eq!(span(&exec("\\8", "", "8")), Some((0, 1)));
        assert_eq!(span(&exec("\\u{41}", "", &"u".repeat(41))), Some((0, 41)));
        assert_eq!(span(&exec("\\q", "", "q")), Some((0, 1)));
    }

    #[test]
    fn anchors_and_word_boundaries() {
        assert_eq!(span(&exec("^abc$", "", "abc")), Some((0, 3)));
        assert_eq!(span(&exec("^b", "", "a\nb")), None);
        assert_eq!(span(&exec("^b", "m", "a\nb")), Some((2, 3)));
        assert_eq!(span(&exec("a$", "m", "a\nb")), Some((0, 1)));
        assert_eq!(span(&exec("\\bword\\b", "", "a word!")), Some((2, 6)));
        assert_eq!(span(&exec("\\Bord", "", "word")), Some((1, 4)));
    }

    #[test]
    fn alternation_groups_and_quantifiers() {
        let matched = exec("(a|b)+", "", "abba").expect("match");
        assert_eq!((matched.start, matched.end), (0, 4));
        assert_eq!(matched.capture(1), Some((3, 4)));
        assert_eq!(span(&exec("(?:ab)+", "", "abab")), Some((0, 4)));
        assert_eq!(span(&exec("a{2,4}", "", "aaaaa")), Some((0, 4)));
        assert_eq!(span(&exec("a{2,4}?", "", "aaaaa")), Some((0, 2)));
        assert_eq!(span(&exec("a+?", "", "aaa")), Some((0, 1)));
    }

    #[test]
    fn captures_include_unmatched_slots() {
        let matched = exec("(a)?(b)", "", "b").expect("match");
        assert_eq!(matched.captures.len(), 3);
        assert_eq!(matched.capture(0), Some((0, 1)));
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 1)));
    }

    #[test]
    fn repeated_groups_clear_inner_captures() {
        let matched = exec("(?:(a)|b)*", "", "ab").expect("match");
        assert_eq!(matched.capture(1), None);

        let matched = exec("((a)|(b))*", "", "ab").expect("match");
        assert_eq!(matched.capture(1), Some((1, 2)));
        assert_eq!(matched.capture(2), None);
        assert_eq!(matched.capture(3), Some((1, 2)));
    }

    #[test]
    fn backreferences() {
        assert_eq!(span(&exec("(ab)\\1", "", "abab")), Some((0, 4)));
        assert_eq!(span(&exec("(a)?b\\1", "", "b")), Some((0, 1)));
        assert_eq!(span(&exec("(a*)\\1", "", "aa")), Some((0, 2)));
        assert_eq!(span(&exec("(a)\\1", "i", "aA")), Some((0, 2)));
        assert_eq!(span(&exec("\\1(a)", "", "aa")), Some((0, 1)));
    }

    #[test]
    fn ignore_case_and_utf16_offsets() {
        assert_eq!(span(&exec("abc", "i", "xABC")), Some((1, 4)));
        assert_eq!(span(&exec("é", "i", "É")), Some((0, 1)));
        assert_eq!(span(&exec("Σ", "i", "σ")), Some((0, 1)));
        assert_eq!(span(&exec("Σ", "i", "ς")), Some((0, 1)));
        assert_eq!(span(&exec("k", "i", "\u{212a}")), None);

        let matched = exec(".", "", "😀").expect("match");
        assert_eq!((matched.start, matched.end), (0, 1));
        let matched = exec("..", "", "😀").expect("match");
        assert_eq!((matched.start, matched.end), (0, 2));
    }

    fn exec_units(pattern: &[u16], flags: &str, input: &[u16]) -> Option<Match> {
        Regex::new_utf16(pattern, Flags::parse(flags).expect("flags"))
            .expect("pattern compiles")
            .exec(input, 0)
            .expect("matching succeeds")
    }

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn unicode_surrogates_are_code_points() {
        assert_eq!(span(&exec(".", "u", "😀")), Some((0, 2)));
        assert_eq!(span(&exec("..", "u", "😀")), None);
        assert_eq!(span(&exec("😀", "u", "a😀b")), Some((1, 3)));
        assert_eq!(span(&exec("😀+", "u", "😀😀x")), Some((0, 4)));
        assert_eq!(span(&exec(".+", "u", "a😀b")), Some((0, 4)));
        for lone in [0xd800u16, 0xdc00] {
            assert_eq!(span(&exec_units(&[lone], "u", &[lone])), Some((0, 1)));
            assert_eq!(span(&exec_units(&[lone], "u", &utf16("😀"))), None);
        }
        assert_eq!(
            span(&exec_units(&utf16(".",), "u", &[0xd800])),
            Some((0, 1))
        );
    }

    #[test]
    fn unicode_escapes_and_classes_use_code_points() {
        assert_eq!(span(&exec(r"\u{1f600}", "u", "a😀b")), Some((1, 3)));
        assert_eq!(span(&exec(r"\uD83D\uDE00", "u", "a😀b")), Some((1, 3)));
        assert_eq!(span(&exec(r"\uD83D\u{DE00}", "u", "😀")), None);
        assert_eq!(span(&exec("[😀]", "u", "a😀b")), Some((1, 3)));
        assert_eq!(span(&exec("[😀-😃]+", "u", "😀😁😃x")), Some((0, 6)));
        assert_eq!(span(&exec("[^a]", "u", "😀")), Some((0, 2)));
        assert_eq!(span(&exec(r"[\uD800-\uDFFF]", "u", "😀")), None);
        assert_eq!(
            span(&exec_units(&utf16(r"[\uD800-\uDFFF]"), "u", &[0xd800])),
            Some((0, 1))
        );
        assert_eq!(span(&exec(r"\D", "u", "😀")), Some((0, 2)));
        assert_eq!(span(&exec(r"\W", "u", "😀")), Some((0, 2)));
        assert_eq!(span(&exec(r"\S", "u", "😀")), Some((0, 2)));
        assert_eq!(span(&exec(r"[\d]", "u", "😀")), None);
    }

    #[test]
    fn unicode_quantifiers_captures_and_backreferences() {
        let matched = exec("(😀)(😁)", "u", "😀😁").expect("astral captures");
        assert_eq!((matched.start, matched.end), (0, 4));
        assert_eq!(matched.capture(1), Some((0, 2)));
        assert_eq!(matched.capture(2), Some((2, 4)));

        assert_eq!(span(&exec("(?:😀)+", "u", "😀😀😁")), Some((0, 4)));
        assert_eq!(span(&exec("😀{2}", "u", "😀😀x")), Some((0, 4)));
        assert_eq!(span(&exec(".*", "u", "😀x😀")), Some((0, 5)));
        assert_eq!(span(&exec(".*?", "u", "😀x")), Some((0, 0)));
        assert_eq!(span(&exec(r"(😀)\1", "u", "😀😀")), Some((0, 4)));
        assert_eq!(span(&exec(r"(𐐀)\1", "iu", "𐐀𐐨")), Some((0, 4)));
        assert_eq!(span(&exec("(?=(😀))😀", "u", "😀")), Some((0, 2)));
        assert_eq!(span(&exec("(?!😀)😁", "u", "😁")), Some((0, 2)));

        let matched = exec(r"([a\u{10000}]{2})Z|(.)", "u", "\u{10000}\u{10000}X")
            .expect("mixed-width fallback");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 2)));
        assert_eq!(
            span(&exec(
                r"[a\u{10000}]{2}Z|\u{10000}\u{10000}",
                "u",
                "\u{10000}\u{10000}X",
            )),
            Some((0, 4))
        );
        assert_eq!(
            span(&exec(r"[a\u{10000}]{2}Z", "u", "\u{10000}\u{10000}Z",)),
            Some((0, 5))
        );
        assert_eq!(
            span(&exec(r"[^b]{3}Z", "u", "\u{10000}\u{10000}\u{10000}Z",)),
            Some((0, 7))
        );
    }

    #[test]
    fn unicode_last_index_uses_code_unit_offsets() {
        let global = regex("a", "gu");
        assert_eq!(
            span(&global.exec_str("a😀a", 2).expect("global")),
            Some((3, 4))
        );
        assert_eq!(
            span(&global.exec_str("a😀a", 1).expect("boundary")),
            Some((3, 4))
        );

        let sticky = regex("😀", "yu");
        assert_eq!(
            span(&sticky.exec_str("a😀", 1).expect("boundary")),
            Some((1, 3))
        );
        assert_eq!(span(&sticky.exec_str("a😀", 2).expect("mid-pair")), None);

        let empty = regex("(?:)", "gu");
        assert_eq!(
            span(&empty.exec_str("😀", 1).expect("empty mid")),
            Some((1, 1))
        );
    }

    #[test]
    fn unicode_identity_and_escape_errors() {
        for pattern in [r"\a", r"\-", r"\q", r"\x4", r"\u12G4", r"\c1"] {
            assert!(
                matches!(
                    Regex::new(pattern, "u"),
                    Err(CompileError::InvalidUnicodeEscape
                        | CompileError::InvalidUnicodeEscapeSequence
                        | CompileError::InvalidControlEscape)
                ),
                "{pattern:?}"
            );
        }
        assert_eq!(
            Regex::new(r"\u{110000}", "u").unwrap_err(),
            CompileError::InvalidUnicodeCodePointEscape
        );
        assert_eq!(
            Regex::new(r"\8", "u").unwrap_err(),
            CompileError::InvalidBackreference
        );
        assert_eq!(
            Regex::new(r"\00", "u").unwrap_err(),
            CompileError::InvalidOctalEscape
        );
        assert_eq!(
            Regex::new(r"[\1]", "u").unwrap_err(),
            CompileError::InvalidOctalEscape
        );
        for pattern in [r"[\d-a]", r"[a-\d]", r"[\w-\d]", r"[\d--]"] {
            assert_eq!(
                Regex::new(pattern, "u").unwrap_err(),
                CompileError::InvalidRange,
                "{pattern:?}"
            );
        }
        assert!(Regex::new(r"[\d-]", "u").is_ok());
        assert!(Regex::new(r"[-\d]", "u").is_ok());
        assert!(Regex::new(r"\p{Letter}", "u").is_ok());
        assert!(Regex::new(r"\p{Script=Greek}", "u").is_ok());
        assert_eq!(
            Regex::new(r"\p{Script=Bogus}", "u").unwrap_err(),
            CompileError::InvalidUnicodePropertyExpression
        );
        assert_eq!(
            Regex::new("a{", "u").unwrap_err(),
            CompileError::IncompleteQuantifier
        );
        assert_eq!(
            Regex::new("]", "u").unwrap_err(),
            CompileError::UnmatchedBracket
        );
        assert_eq!(
            Regex::new("}", "u").unwrap_err(),
            CompileError::UnmatchedBracket
        );
        assert!(Regex::new(r"\/", "u").is_ok());
        assert!(Regex::new(r"[\-]", "u").is_ok());
    }

    #[test]
    fn unicode_property_escapes_cover_binary_properties() {
        assert!(matches(r"\p{ASCII}", "u", "A"));
        assert!(matches(r"\p{ASCII}", "u", "\u{7f}"));
        assert!(!matches(r"\p{ASCII}", "u", "\u{80}"));
        assert!(!matches(r"\p{ASCII}", "u", "😀"));

        assert!(matches(r"\p{Any}", "u", "😀"));
        assert!(matches(r"\p{Any}", "u", "\u{10ffff}"));
        assert_eq!(span(&exec(r"\p{Any}+", "u", "😀x")), Some((0, 3)));
        assert_eq!(span(&exec(r"\p{ASCII}+", "u", "😀A")), Some((2, 3)));

        for ch in [
            "\u{9}", "\u{d}", "\u{20}", "\u{85}", "\u{a0}", "\u{1680}", "\u{2000}", "\u{2028}",
            "\u{2029}", "\u{202f}", "\u{205f}", "\u{3000}",
        ] {
            assert!(
                matches(r"\p{White_Space}", "u", ch),
                "U+{:04X}",
                ch.chars().next().unwrap() as u32
            );
        }
        for ch in ["\u{feff}", "\u{200b}", "A"] {
            assert!(!matches(r"\p{White_Space}", "u", ch), "{ch:?}");
        }

        for ch in ['0', '9', 'A', 'F', 'a', 'f'] {
            assert!(
                matches(r"\p{ASCII_Hex_Digit}", "u", &ch.to_string()),
                "{ch:?}"
            );
        }
        for ch in ['G', 'g', 'Ａ'] {
            assert!(
                !matches(r"\p{ASCII_Hex_Digit}", "u", &ch.to_string()),
                "{ch:?}"
            );
        }
        assert!(matches(r"\p{Hex_Digit}", "u", "Ａ"));

        assert!(matches(r"\P{ASCII}", "u", "😀"));
        assert!(!matches(r"\P{ASCII}", "u", "A"));
        assert!(!matches(r"\P{Any}", "u", "😀"));

        assert!(matches(r"[\p{ASCII}]", "u", "A"));
        assert!(matches(r"[^\p{ASCII}]", "u", "😀"));
        assert!(!matches(r"[^\p{ASCII}]", "u", "A"));
        assert!(matches(r"[\P{ASCII}]", "u", "😀"));
        assert!(!matches(r"[\P{ASCII}]", "u", "A"));
        assert!(matches(r"[^\P{ASCII}]", "u", "A"));
        assert!(!matches(r"[^\P{ASCII}]", "u", "😀"));
        assert!(matches(r"[a\p{White_Space}]", "u", "\u{3000}"));
        assert!(!matches(r"[a\p{White_Space}]", "u", "b"));

        assert!(matches(r"\p{ASCII}", "iu", "\u{212a}"));
        assert!(matches(r"\p{ASCII}", "iu", "\u{17f}"));
        assert!(!matches(r"\p{ASCII}", "iu", "\u{131}"));
        assert!(matches(r"\P{ASCII}", "iu", "k"));
        assert!(!matches(r"\P{ASCII}", "iu", "!"));
        assert!(matches(r"\p{ASCII_Hex_Digit}", "iu", "a"));
        assert!(matches(r"\p{Lowercase}", "iu", "A"));
        assert!(matches(r"\P{Lowercase}", "iu", "a"));
        assert!(matches(r"(?i:\p{ASCII})", "u", "\u{212a}"));
        assert!(!matches(r"(?-i:\p{ASCII})", "iu", "\u{212a}"));
    }

    #[test]
    fn unicode_general_category_properties_match_aliases_groups_and_astral() {
        assert!(matches(r"\p{Lu}", "u", "A"));
        assert!(!matches(r"\p{Lu}", "u", "a"));
        assert!(matches(r"\p{Uppercase_Letter}", "u", "A"));
        assert!(matches(r"\p{gc=Lu}", "u", "A"));
        assert!(matches(r"\p{General_Category=L}", "u", "a"));
        assert!(matches(r"\p{Letter}", "u", "𐐀"));
        assert!(matches(r"\p{L}", "u", "𐐀"));
        assert!(matches(r"\p{LC}", "u", "ǅ"));
        assert!(matches(r"\p{Lt}", "u", "ǅ"));
        assert!(matches(r"\p{Titlecase_Letter}", "u", "ǅ"));
        assert!(!matches(r"\p{Lt}", "u", "A"));
        assert!(matches(r"\p{Nd}", "u", "𝟘"));
        assert!(matches(r"\p{Decimal_Number}", "u", "٠"));
        assert!(matches(r"\p{Nl}", "u", "Ⅷ"));
        assert!(matches(r"\p{No}", "u", "½"));
        assert!(matches(r"\p{Cn}", "u", "\u{0378}"));
        assert!(matches(r"\p{Unassigned}", "u", "\u{e0000}"));
        assert!(!matches(r"\p{Cn}", "u", "A"));
        assert!(matches(r"\p{C}", "u", "\u{0}"));
        assert!(matches(r"\p{Cc}", "u", "\u{7f}"));
        assert!(matches(r"\p{Cf}", "u", "\u{ad}"));
        assert!(
            exec_units(
                &r"\p{Cs}".encode_utf16().collect::<Vec<_>>(),
                "u",
                &[0xd800]
            )
            .is_some()
        );
        assert!(matches(r"\p{Co}", "u", "\u{e000}"));
        assert!(matches(r"\p{Zs}", "u", "\u{3000}"));
        assert!(matches(r"\p{P}", "u", "！"));
        assert!(matches(r"\p{S}", "u", "😀"));
        assert!(matches(r"\p{So}", "u", "😀"));
        assert!(matches(r"\p{Assigned}", "u", "𐐀"));
        assert!(!matches(r"\p{Assigned}", "u", "\u{e0000}"));

        assert!(matches(r"\P{Lu}", "u", "a"));
        assert!(!matches(r"\P{Lu}", "u", "A"));
        assert!(matches(r"\P{Lu}", "u", "𐐨"));
        assert!(matches(r"\P{Cn}", "u", "A"));
        assert!(!matches(r"\P{Cn}", "u", "\u{0378}"));
        assert!(matches(r"\P{Assigned}", "u", "\u{e0000}"));

        assert!(matches(r"[\p{Lu}]", "u", "A"));
        assert!(!matches(r"[^\p{Lu}]", "u", "A"));
        assert!(matches(r"[^\p{Lu}]", "u", "a"));
        assert!(matches(r"[\P{Cn}]", "u", "A"));
        assert!(matches(r"[^\P{Cn}]", "u", "\u{0378}"));

        assert!(matches(r"\p{Lu}", "iu", "a"));
        assert!(matches(r"\p{Ll}", "iu", "A"));
        assert!(matches(r"\p{Lt}", "iu", "\u{01c4}"));
        assert!(matches(r"\p{Lt}", "iu", "\u{01c6}"));
        assert!(matches(r"\p{Lu}", "iu", "𐐨"));
        assert!(matches(r"\p{Ll}", "iu", "𐐀"));
        assert!(matches(r"\P{Lu}", "iu", "A"));
        assert!(matches(r"\P{Lu}", "iu", "a"));
        assert!(matches(r"\P{Lu}", "iu", "1"));
        assert!(!matches(r"\P{Nd}", "iu", "1"));
    }

    #[test]
    fn unicode_property_escape_diagnostics() {
        for pattern in [
            r"\p",
            r"\p{",
            r"\p{}",
            r"\p{ASCII",
            r"\p{Bogus}",
            r"\p{ascii}",
            r"\p{a=b=c}",
            r"\p{=ASCII}",
            r"\p{ASCII=}",
            r"\p{gc}",
            r"\p{ASCII-}",
            r"\p{ASCII }",
        ] {
            assert_eq!(
                Regex::new(pattern, "u").unwrap_err(),
                CompileError::InvalidUnicodePropertyExpression,
                "{pattern:?}"
            );
        }
        for pattern in [
            r"\p{Lu}",
            r"\p{gc=Lu}",
            r"\p{General_Category=Letter}",
            r"\p{Cn}",
            r"\p{Unassigned}",
            r"\p{L}",
            r"\p{LC}",
            r"\p{cntrl}",
            r"\p{digit}",
            r"\p{punct}",
            r"\p{Script=Greek}",
            r"\p{sc=Grek}",
            r"\p{Script=Latin}",
            r"\p{scx=Latn}",
            r"\p{Script=Unknown}",
            r"\p{scx=Zzzz}",
        ] {
            assert!(Regex::new(pattern, "u").is_ok(), "{pattern:?}");
        }
        for pattern in [
            r"\p{gc=Greek}",
            r"\p{General_Category=Bogus}",
            r"\p{gc=Bogus}",
            r"\p{Greek}",
            r"\p{Latn}",
            r"\p{Script=Bogus}",
            r"\p{scx=Bogus}",
            r"\p{Script=Hrkt}",
            r"\p{sc=Katakana_Or_Hiragana}",
        ] {
            assert_eq!(
                Regex::new(pattern, "u").unwrap_err(),
                CompileError::InvalidUnicodePropertyExpression,
                "{pattern:?}"
            );
        }
        assert!(Regex::new(r"\p", "").is_ok());
        assert!(Regex::new(r"[\p{ASCII}]", "").is_ok());
    }

    #[test]
    fn unicode_script_properties_match_aliases_extensions_unknown_and_astral() {
        for (pattern, input) in [
            (r"\p{Script=Latin}", "A"),
            (r"\p{Script=Latin}", "é"),
            (r"\p{Script=Latin}", "\u{212a}"),
            (r"\p{Script=Latin}", "\u{17f}"),
            (r"\p{Script=Deseret}", "\u{10400}"),
            (r"\p{sc=Dsrt}", "\u{10428}"),
            (r"\p{Script=Greek}", "μ"),
            (r"\p{sc=Grek}", "\u{03bc}"),
            (r"\p{Script=Common}", "0"),
            (r"\p{Script=Common}", "-"),
            (r"\p{Script=Common}", "😀"),
            (r"\p{Script=Common}", "\u{3000}"),
            (r"\p{Script=Inherited}", "\u{301}"),
            (r"\p{Script=Inherited}", "\u{200d}"),
            (r"\p{Script=Han}", "\u{3005}"),
            (r"\p{Script=Han}", "\u{20000}"),
            (r"\p{Script=Unknown}", "\u{0378}"),
            (r"\p{Script=Unknown}", "\u{e0000}"),
            (r"\p{Script=Zzzz}", "\u{e0000}"),
            (r"\p{Script_Extensions=Latin}", "\u{301}"),
            (r"\p{Script_Extensions=Greek}", "\u{301}"),
            (r"\p{Script_Extensions=Han}", "\u{3005}"),
            (r"\p{Script_Extensions=Arabic}", "\u{640}"),
            (r"\p{Script_Extensions=Syriac}", "\u{640}"),
            (r"\p{Script_Extensions=Common}", "0"),
            (r"\p{Script_Extensions=Unknown}", "\u{e0000}"),
        ] {
            assert!(matches(pattern, "u", input), "{pattern:?} {input:?}");
        }
        for (pattern, input) in [
            (r"\p{Script=Latin}", "μ"),
            (r"\p{Script=Greek}", "\u{212a}"),
            (r"\p{Script=Greek}", "\u{b5}"),
            (r"\p{Script=Inherited}", "x"),
            (r"\p{Script_Extensions=Inherited}", "\u{301}"),
            (r"\p{Script_Extensions=Katakana}", "\u{3005}"),
            (r"\p{Script=Unknown}", "A"),
        ] {
            assert!(!matches(pattern, "u", input), "{pattern:?} {input:?}");
        }

        assert!(matches(r"\P{Script=Latin}", "u", "μ"));
        assert!(!matches(r"\P{Script=Latin}", "u", "A"));
        assert!(matches(r"\P{Script=Latin}", "u", "\u{10428}"));
        assert!(matches(r"\P{Script=Unknown}", "u", "A"));
        assert!(!matches(r"\P{Script=Unknown}", "u", "\u{e0000}"));
        assert!(matches(r"[\p{Script=Latin}]", "u", "A"));
        assert!(!matches(r"[^\p{Script=Latin}]", "u", "A"));
        assert!(matches(r"[^\p{Script=Latin}]", "u", "μ"));
        assert!(matches(r"[\P{Script=Unknown}]", "u", "A"));

        assert!(matches(r"\p{Script=Latin}", "iu", "\u{212a}"));
        assert!(matches(r"\p{Script=Greek}", "iu", "\u{b5}"));
        assert!(matches(r"\p{Script=Deseret}", "iu", "\u{10428}"));
        assert!(matches(r"\p{Script=Deseret}", "iu", "\u{10400}"));
        assert!(!matches(r"\p{Script=Latin}", "iu", "\u{10428}"));
        assert!(matches(r"\P{Script=Latin}", "iu", "\u{10400}"));
        assert!(matches(r"\P{Script=Greek}", "iu", "\u{b5}"));
    }

    #[test]
    fn unicode_ignore_case_folds_astral_and_special_pairs() {
        assert_eq!(span(&exec("𐐀", "iu", "𐐨")), Some((0, 2)));
        assert_eq!(span(&exec("k", "iu", "K")), Some((0, 1)));
        assert_eq!(span(&exec("s", "iu", "ſ")), Some((0, 1)));
        assert_eq!(span(&exec("µ", "iu", "μ")), Some((0, 1)));
        assert_eq!(span(&exec("i", "iu", "ı")), None);
    }

    #[test]
    fn unicode_sets_nested_operations_and_complements() {
        fn has(pattern: &str, flags: &str, input: &str) -> bool {
            matches(pattern, flags, input)
        }

        assert!(!has("^[[a-z]&&[A-Z]]$", "v", "a"));
        assert!(has("^[[a-z]&&[A-Z]]$", "iv", "a"));
        assert!(has("^[[a-z]&&[A-Z]]$", "iv", "A"));
        assert!(has("^[a--b]$", "v", "a"));
        assert!(!has("^[a--b]$", "v", "b"));
        assert!(has("^[[a-z]--[aeiou]]$", "v", "b"));
        assert!(!has("^[[a-z]--[aeiou]]$", "v", "a"));
        assert!(has("^[[^a]b]$", "v", "b"));
        assert!(has("^[[^a]b]$", "v", "c"));
        assert!(!has("^[[^a]b]$", "v", "a"));
        assert!(has("^[^[a]b]$", "v", "c"));
        assert!(!has("^[^[a]b]$", "v", "a"));
        assert!(!has("^[^[a]b]$", "v", "b"));
        assert!(has("^[a[b]c]$", "v", "b"));
        assert!(has("^[[]a]$", "v", "a"));
        assert!(has("^[[\\p{L}]1]$", "v", "é"));
        assert!(has("^[[\\p{L}]1]$", "v", "1"));
        assert!(has("^[\\p{White_Space}&&\\p{ASCII}]$", "v", " "));
        assert!(!has("^[\\p{White_Space}&&\\p{ASCII}]$", "v", "\u{2028}"));
        assert!(!has("^[\\p{White_Space}--\\p{ASCII}]$", "v", " "));
        assert!(has("^[\\p{White_Space}--\\p{ASCII}]$", "v", "\u{2028}"));
        assert!(has("^[\\p{ASCII}--&]$", "v", "b"));
        assert!(!has("^[\\p{ASCII}--&]$", "v", "&"));
        assert!(has("^[\\p{ASCII}--\\&]$", "v", "b"));
        assert!(!has("^[\\p{ASCII}--\\&]$", "v", "&"));
        assert!(has("^[&]$", "v", "&"));
        assert!(has("^[\\&]$", "v", "&"));
        assert!(has("^[a\\-]$", "v", "-"));
        assert!(has("^[\\-a]$", "v", "-"));
        assert!(!has("^[ab][c--c]$", "v", "a"));
        assert!(has("^[\\p{Any}--\\P{L}--\\P{Lu}]$", "v", "A"));
        assert!(!has("^[\\p{Any}--\\P{L}--\\P{Lu}]$", "v", "a"));
        assert!(!has("^[\\p{Any}--\\P{L}--\\P{Lu}]$", "v", "1"));
        assert!(has("^[f[^a-z]]$", "v", "f"));
        assert!(!has("^[f[^a-z]]$", "v", "a"));
        assert!(has("^[f[^a-z]]$", "v", "2"));
        assert!(!has("^[^f[^a-z]]$", "v", "f"));
        assert!(has("^[^f[^a-z]]$", "v", "a"));
        assert!(!has("^[^f[^a-z]]$", "v", "2"));
        assert!(has("^[^\\q{a}]$", "v", "b"));
        assert!(!has("^[^\\q{a}]$", "v", "a"));
        assert!(has("^[^[\\q{a}]]$", "v", "b"));
        assert!(!has("^[^[\\q{a}]]$", "v", "a"));
    }

    #[test]
    fn unicode_sets_fold_before_complement_and_operations() {
        fn has(pattern: &str, flags: &str, input: &str) -> bool {
            matches(pattern, flags, input)
        }

        // u complements before folding, so Kelvin joins the complement.
        assert!(has("^\\P{ASCII}$", "iu", "\u{212a}"));
        assert!(has("^\\P{ASCII}$", "iu", "k"));
        // v folds before complement, so case variants of ASCII stay out.
        assert!(!has("^\\P{ASCII}$", "iv", "k"));
        assert!(!has("^\\P{ASCII}$", "iv", "\u{212a}"));
        assert!(has("^\\P{ASCII}$", "iv", "é"));

        assert!(!has("^\\P{Lu}$", "iv", "A"));
        assert!(!has("^\\P{Lu}$", "iv", "a"));
        assert!(has("^\\P{Lu}$", "iv", "1"));
        assert!(has("^\\P{Lu}$", "iu", "A"));
        assert!(has("^\\P{Lu}$", "iu", "a"));

        assert!(has("^[\\p{Lu}&&\\p{Ll}]$", "iv", "a"));
        assert!(has("^[\\p{Lu}&&\\p{Ll}]$", "iv", "A"));
        assert!(!has("^[\\p{Lu}&&\\p{Ll}]$", "iv", "\u{aa}"));
        assert!(!has("^[\\p{Lu}--[a-z]]$", "iv", "K"));
        assert!(!has("^[\\p{Lu}--[a-z]]$", "iv", "\u{212a}"));
        assert!(has("^[\\p{Lu}--[a-z]]$", "iv", "\u{c5}"));
        assert!(!has("^[\\P{ASCII}&&[A-Z]]$", "iv", "\u{212a}"));
        assert!(has("^[^[\\p{L}]--\\q{a|K}]$", "iv", "A"));
        assert!(has("^[^[\\p{L}]--\\q{a|K}]$", "iv", "\u{212a}"));
        assert!(!has("^[^[\\p{L}]--\\q{a|K}]$", "iv", "b"));
    }

    #[test]
    fn unicode_sets_string_disjunctions_and_order() {
        assert_eq!(span(&exec("^[\\q{ab}c]$", "v", "ab")), Some((0, 2)));
        assert_eq!(span(&exec("^[\\q{ab}c]$", "v", "c")), Some((0, 1)));
        assert_eq!(span(&exec("^[\\q{ab}c]$", "v", "a")), None);
        assert_eq!(span(&exec("^[\\q{ab}c]$", "v", "abc")), None);
        assert_eq!(span(&exec("^[\\q{ab|cd}e]$", "v", "cd")), Some((0, 2)));
        assert_eq!(span(&exec("^[\\q{ab|cd}e]$", "v", "e")), Some((0, 1)));
        assert_eq!(span(&exec("^[\\q{ab|cd}e]$", "v", "abe")), None);

        // Longer strings are tried first.
        assert_eq!(span(&exec("^[\\q{a|ab}]$", "v", "ab")), Some((0, 2)));
        assert_eq!(span(&exec("^[\\q{ab|abc}]$", "v", "abc")), Some((0, 3)));

        // Empty strings are valid class members.
        assert_eq!(span(&exec("^[\\q{}]$", "v", "")), Some((0, 0)));
        assert_eq!(span(&exec("^[\\q{}]*$", "v", "")), Some((0, 0)));
        assert_eq!(span(&exec("^[\\q{|34||12}]*$", "v", "3412")), Some((0, 4)));

        // Escaped punctuators and string alternation.
        assert_eq!(span(&exec("^[a\\q{\\(\\)}]{2}$", "v", "()a")), Some((0, 3)));
        assert_eq!(span(&exec("^[a\\q{\\(\\)}]+$", "v", "()a()")), Some((0, 5)));
        assert_eq!(span(&exec("^[a\\q{\\=\\=}]+$", "v", "==a==")), Some((0, 5)));
        assert_eq!(
            span(&exec(
                "^[\\&\\-\\!\\#\\%\\,\\:\\;\\<\\=\\>\\@\\`\\~]*$",
                "v",
                "&-!#%,:;<=>@`~"
            )),
            Some((0, 14))
        );

        // Set operations mix single code points and strings.
        assert_eq!(span(&exec("^[a&&[\\q{a|ab}]]$", "v", "a")), Some((0, 1)));
        assert_eq!(span(&exec("^[a&&[\\q{a|ab}]]$", "v", "ab")), None);
        assert_eq!(span(&exec("^[[\\q{a|ab}]&&a]$", "v", "a")), Some((0, 1)));
        assert_eq!(span(&exec("^[[\\q{a|ab}]--a]$", "v", "ab")), Some((0, 2)));
        assert_eq!(span(&exec("^[a--[\\q{ab}]]$", "v", "ab")), None);
        assert_eq!(span(&exec("[a&&[\\q{a|ab}]]", "v", "ab")), Some((0, 1)));
        assert_eq!(span(&exec("[a--[\\q{ab}]]", "v", "ab")), Some((0, 1)));
        assert_eq!(
            span(&exec("[\\p{ASCII}--[a-z]][\\.!]", "v", "TEST!")),
            Some((3, 5))
        );
        assert_eq!(span(&exec("^[\\q{ab}]$", "iv", "AB")), Some((0, 2)));
        assert_eq!(
            span(&exec("^[\\u{10400}-\\u{10427}]$", "iv", "\u{10428}")),
            Some((0, 2))
        );
        assert_eq!(
            span(&exec("^[\\u{10428}-\\u{1044f}]$", "iv", "\u{10400}")),
            Some((0, 2))
        );
        assert_eq!(span(&exec("^[a-z]$", "iv", "\u{212a}")), Some((0, 1)));
        assert_eq!(span(&exec("^[\\q{}--\\q{}]$", "v", "")), None);
        assert_eq!(span(&exec("^[\\q{}&&\\q{}]$", "v", "")), Some((0, 0)));
        assert_eq!(span(&exec("^[\\q{}--a]$", "v", "")), Some((0, 0)));
        assert_eq!(span(&exec("^[\\q{}--a]$", "v", "a")), None);
        // Yarr folds one-code-point strings before set operations but keeps
        // longer strings raw; their Char terms still match case-insensitively.
        assert_eq!(span(&exec("^[\\q{A}--\\q{a}]$", "iv", "A")), None);
        assert_eq!(
            span(&exec("^[\\q{AB}--\\q{ab}]$", "iv", "AB")),
            Some((0, 2))
        );
        assert_eq!(
            span(&exec("^[\\q{AB}--\\q{ab}]$", "iv", "ab")),
            Some((0, 2))
        );
        assert_eq!(span(&exec("^[\\q{\\u{0095}|k}]$", "iv", "k")), Some((0, 1)));
        assert_eq!(span(&exec("^[\\q{\\u{0095}|s}]$", "iv", "s")), Some((0, 1)));

        // Optional string classes and backtracking.
        assert_eq!(span(&exec("a?[\\q{bc}]?", "v", "a")), Some((0, 1)));
        assert_eq!(span(&exec("a?[\\q{bc}]?", "v", "ab")), Some((0, 1)));
        assert_eq!(span(&exec("a?[\\q{bc}]?", "v", "abc")), Some((0, 3)));
        assert_eq!(span(&exec("a?[\\q{bc}]?", "v", "bc")), Some((0, 2)));

        // Backward assertions match string members from the right.
        assert_eq!(
            span(&exec("(?<=[\\q{\\u{1F600}a|b}])x", "v", "\u{1F600}ax")),
            Some((3, 4))
        );
        assert_eq!(
            span(&exec("(?<=[\\q{\\u{1F600}a|b}])x", "v", "bx")),
            Some((1, 2))
        );
        assert_eq!(span(&exec("(?<=[\\q{\\u{1F600}a|b}])x", "v", "ax")), None);
        let matched = exec(
            "(?<=([\\q{\\u{1F600}\\u{1F601}|a}]))x",
            "v",
            "\u{1F600}\u{1F601}x",
        )
        .expect("string lookbehind");
        assert_eq!(matched.capture(1), Some((0, 4)));
        assert_eq!(
            span(&exec(
                "(?<=([\\q{\\u{1F600}\\u{1F601}|a}]))x",
                "v",
                "\u{1F601}x"
            )),
            None
        );
        let matched = exec("(?<=([\\q{\\u{1F600}\\u{1F601}|a}]))x", "v", "\u{1F600}ax")
            .expect("short string lookbehind");
        assert_eq!(matched.capture(1), Some((2, 3)));
    }

    #[test]
    fn unicode_sets_reject_malformed_class_sets() {
        let error = |pattern: &str| Regex::new(pattern, "v").unwrap_err();

        for pattern in [
            "[a-]",
            "[\\d-]",
            "[a-z\\d-]",
            "[\\p{ASCII}-]",
            "[a-[b]]",
            "[\\d-[b]]",
            "[a&&&]",
            "[a&&&\\p{White_Space}]",
            "[a&&-]",
            "[a&&(]",
            "[a&&)]",
            "[a&&]]",
            "[a&&{]",
            "[a&&}]",
            "[a&&/]",
            "[a&&|]",
            "[a&&&&]",
            "[a-b-c]",
            "[\\q{ab]",
        ] {
            assert_eq!(
                error(pattern),
                CompileError::InvalidClassSetCharacter,
                "{pattern}"
            );
        }
        for pattern in [
            "[a&&1\\q{XYZ}]",
            "[a-z&&1\\q{XYZ}]",
            "[a--x1]",
            "[a&&!!]",
            "[a&&##]",
            "[a&&$$]",
            "[a&&%%]",
            "[a&&**]",
            "[a&&++]",
            "[a&&,,]",
            "[a&&..]",
            "[a&&::]",
            "[a&&;;]",
            "[a&&<<]",
            "[a&&==]",
            "[a&&>>]",
            "[a&&??]",
            "[a&&@@]",
            "[a&&^^]",
            "[a&&``]",
            "[a&&~~]",
            "[\\q{ab}-c]",
            "[[a]-c]",
            "[a&&[b]c]",
            "[a--[b]c]",
        ] {
            assert_eq!(
                error(pattern),
                CompileError::InvalidClassSetOperation,
                "{pattern}"
            );
        }
        for pattern in ["[a&&[]", "[a-", "[\\q{ab}"] {
            assert_eq!(
                error(pattern),
                CompileError::CharacterClassUnmatched,
                "{pattern}"
            );
        }
        assert_eq!(
            error("[\\q{ab"),
            CompileError::ClassStringDisjunctionUnmatched
        );
        for pattern in ["[^[\\q{ab}]]", "[^\\q{}]"] {
            assert_eq!(
                error(pattern),
                CompileError::NegatedClassSetMayContainStrings,
                "{pattern}"
            );
        }
        for pattern in ["\\q{a}", "\\&", "\\!", "[\\q{\\p{L}}]"] {
            assert_eq!(
                error(pattern),
                CompileError::InvalidUnicodeEscape,
                "{pattern}"
            );
        }
        assert!(Regex::new("a", "v").is_ok());
        assert_eq!(
            Regex::new("a", "uv").unwrap_err(),
            CompileError::InvalidRegularExpressionFlags
        );
        assert_eq!(
            Regex::new("a", "vv").unwrap_err(),
            CompileError::InvalidRegularExpressionFlags
        );
    }

    #[test]
    fn unicode_sets_named_captures_and_assertions() {
        let matched = exec(r"(?<x>[\q{ab}]+)\k<x>", "v", "abab").expect("named string backref");
        assert_eq!((matched.start, matched.end), (0, 4));
        assert_eq!(matched.capture(1), Some((0, 2)));

        let matched = exec(r"(?<x>a)|(?<x>[\q{bc}])", "v", "bc").expect("duplicate name");
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 2)));
        assert_eq!(
            regex(r"(?<x>a)|(?<x>[\q{bc}])", "v").named_groups()[0].capture(&matched),
            Some((0, 2))
        );

        let matched = exec(r"(?<=([\q{ab}]))\1", "v", "abab").expect("lookbehind string capture");
        assert_eq!((matched.start, matched.end), (2, 4));
        assert_eq!(matched.capture(1), Some((0, 2)));

        let matched = exec(r"(?:(?<=(a))b(\1))+", "v", "abaaba").expect("repeated assertion");
        assert_eq!((matched.start, matched.end), (1, 3));
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(2), Some((2, 3)));

        assert_eq!(span(&exec(r"(?<=(a)(?<=\1)b)c", "v", "abc")), Some((2, 3)));
        assert_eq!(span(&exec(r"(?<=(a)(?<!\1)b)c", "v", "abc")), None);

        let matched =
            exec(r"(?<x>[\q{ab}])|(?<x>c)\k<x>", "v", "cc").expect("duplicate string backref");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 1)));

        let matched = exec(r"(?:(?=([\q{ab}]))x|ab)", "v", "ab").expect("assertion alternative");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), None);

        assert_eq!(
            span(&exec(r"(?<=[\u{1F600}-\u{1F60F}])x", "v", "\u{1F600}x")),
            Some((2, 3))
        );
        assert_eq!(
            span(&exec(
                r"(?<=[[\u{1F600}-\u{1F60F}]--[\u{1F601}]])x",
                "v",
                "\u{1F600}x"
            )),
            Some((2, 3))
        );
        assert_eq!(
            span(&exec(
                r"(?<=[[\u{1F600}-\u{1F60F}]--[\u{1F601}]])x",
                "v",
                "\u{1F601}x"
            )),
            None
        );
        assert_eq!(
            span(&exec(
                r"(?<=[[\u{1F600}-\u{1F60F}]&&[\u{1F601}a]])x",
                "v",
                "\u{1F601}x"
            )),
            Some((2, 3))
        );
        assert_eq!(
            span(&exec(
                r"(?<=[[\u{1F600}-\u{1F60F}]&&[\u{1F601}a]])x",
                "v",
                "\u{1F600}x"
            )),
            None
        );
        let matched = exec(r"(?<=(\p{L}))x", "v", "\u{10400}x").expect("astral property");
        assert_eq!(matched.capture(1), Some((0, 2)));
        let matched =
            exec(r"(?<=([^\p{L}]+))x", "v", "a\u{1F600}\u{1F601}x").expect("astral complement");
        assert_eq!((matched.start, matched.end), (5, 6));
        assert_eq!(matched.capture(1), Some((1, 5)));
    }

    #[test]
    fn work_fixtures_are_deterministic() {
        type Case<'a> = (&'a str, &'a str, &'a str, Option<(usize, usize)>, u64);
        let cases: &[Case<'_>] = &[
            ("(?=a){2}a", "", "a", Some((0, 1)), 13),
            ("(?=a)*a", "", "a", Some((0, 1)), 10),
            ("(?:(?=a)b|a)", "", "a", Some((0, 1)), 9),
            ("(?<x>a)|(?<x>b)", "", "b", Some((0, 1)), 6),
            ("[\\q{ab|c}]", "v", "ab", Some((0, 2)), 4),
            ("(?<=([\\q{ab}]))\\1", "v", "abab", Some((2, 4)), 25),
            ("(a)?b(?<=\\1\\1b)", "", "aab", Some((1, 3)), 37),
            ("(?=(a+))*b", "", "aaab", Some((3, 4)), 16),
            ("ab", "", "aaaab", Some((3, 5)), 10),
        ];

        for &(pattern, flags, input, expected_span, expected_steps) in cases {
            let compiled = regex(pattern, flags);
            let units = utf16(input);
            let (matched, steps) = compiled.steps_for(&units, 0).expect("fixture search");
            assert_eq!(span(&matched), expected_span, "{pattern} span");
            assert_eq!(steps, expected_steps, "{pattern} steps");

            // Repeating the same search charges the same amount of work.
            let (_, again) = compiled.steps_for(&units, 0).expect("repeat search");
            assert_eq!(again, steps, "{pattern} repeat steps");

            // The measured cost is exactly the success boundary.
            let mut limited = compiled.clone();
            limited.set_limits(Limits {
                max_steps: steps,
                max_stack_depth: Limits::default().max_stack_depth,
            });
            assert_eq!(
                span(&limited.exec(&units, 0).expect("exact budget")),
                expected_span,
                "{pattern} exact budget"
            );
            limited.set_limits(Limits {
                max_steps: steps - 1,
                max_stack_depth: Limits::default().max_stack_depth,
            });
            assert_eq!(
                limited.exec(&units, 0),
                Err(MatchError::StepLimit),
                "{pattern} one step short"
            );
        }
    }

    #[test]
    fn unicode_sets_handle_many_string_alternatives() {
        let mut pattern = String::from("[\\q{");
        for index in 0..256 {
            if index > 0 {
                pattern.push('|');
            }
            pattern.push_str(&format!("s{index}"));
        }
        pattern.push_str("}--\\q{s1|s2}]");
        let compiled = regex(&pattern, "v");
        assert!(compiled.exec_str("s0", 0).unwrap().is_some());
        assert!(compiled.exec_str("s1", 0).unwrap().is_none());
        assert!(compiled.exec_str("s2", 0).unwrap().is_none());
        assert!(compiled.exec_str("s3", 0).unwrap().is_some());
        assert!(compiled.exec_str("s255", 0).unwrap().is_some());
    }

    #[test]
    fn unicode_sets_bound_nested_class_depth() {
        let pattern = format!("{}a{}", "[".repeat(300), "]".repeat(300));
        assert!(matches!(
            Regex::new(&pattern, "v"),
            Err(CompileError::PatternTooLarge)
        ));
    }

    #[test]
    fn global_and_sticky_last_index() {
        let pattern = regex("a", "g");
        assert_eq!(
            span(&pattern.exec_str("ba", 1).expect("match")),
            Some((1, 2))
        );
        let pattern = regex("a", "y");
        assert_eq!(
            span(&pattern.exec_str("ba", 1).expect("match")),
            Some((1, 2))
        );
        assert_eq!(span(&pattern.exec_str("ba", 0).expect("match")), None);
    }

    #[test]
    fn named_captures_and_backreferences() {
        let pattern = regex("(?<a>x)(?<b>y)", "");
        assert_eq!(
            pattern.named_groups(),
            &[
                NamedGroup {
                    name: utf16("a"),
                    indices: vec![1],
                },
                NamedGroup {
                    name: utf16("b"),
                    indices: vec![2],
                },
            ]
        );
        let matched = pattern.exec_str("xy", 0).unwrap().unwrap();
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(2), Some((1, 2)));

        assert_eq!(span(&exec(r"(?<a>xy)\k<a>", "", "xyxy")), Some((0, 4)));
        assert_eq!(span(&exec(r"\k<a>(?<a>x)", "", "x")), Some((0, 1)));
        assert_eq!(span(&exec(r"(?<a>x)?\k<a>y", "", "y")), Some((0, 1)));
        let matched = exec(r"(?<a>a)(.*?)(\k<a>)", "", "a b a").expect("lazy named backreference");
        assert_eq!((matched.start, matched.end), (0, 5));
        assert_eq!(matched.capture(2), Some((1, 4)));

        let matched = exec("(?<a>x)|(?<a>y)", "", "y").expect("duplicate alternative");
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 1)));
        let pattern = regex("(?<a>x)|(?<a>y)", "");
        assert_eq!(pattern.named_groups()[0].indices, vec![1, 2]);
        assert_eq!(span(&exec(r"(?<a>x)|(?<a>y)\k<a>", "", "yy")), Some((0, 2)));
    }

    #[test]
    fn named_group_names_and_errors() {
        assert!(Regex::new(r"(?<\u0061>x)", "").is_ok());
        assert!(Regex::new(r"(?<\u{1d4d1}>x)", "").is_ok());
        assert!(Regex::new("(?<狸>x)", "").is_ok());
        assert!(Regex::new("(?<😀>x)", "").is_err());
        assert!(Regex::new("(?<1a>x)", "").is_err());
        assert_eq!(
            Regex::new("(?<a>x)(?<a>y)", "").unwrap_err(),
            CompileError::DuplicateGroupName
        );
        assert_eq!(
            Regex::new("(?<a>x(?<a>y))", "").unwrap_err(),
            CompileError::DuplicateGroupName
        );
        assert!(Regex::new("(?:(?<a>x)|(?<a>y))", "").is_ok());
        assert_eq!(
            Regex::new(r"(?<a>x)\k<b>", "").unwrap_err(),
            CompileError::InvalidNamedBackreference
        );
        assert_eq!(
            Regex::new(r"(?<a>x)\k<a", "").unwrap_err(),
            CompileError::InvalidNamedBackreference
        );
        assert!(Regex::new(r"\k<a>x", "").is_ok());
        assert_eq!(span(&exec(r"\k<a>x", "", "k<a>x")), Some((0, 5)));
        assert_eq!(
            Regex::new(r"\k<a>x", "u").unwrap_err(),
            CompileError::InvalidNamedBackreference
        );
    }

    #[test]
    fn duplicate_names_in_disjoint_alternatives() {
        let pattern = regex(r"(?<x>a)|(?<x>b)|(?<x>c)", "");
        assert_eq!(pattern.group_count(), 3);
        assert_eq!(
            pattern.named_groups(),
            &[NamedGroup {
                name: utf16("x"),
                indices: vec![1, 2, 3],
            }]
        );
        for (input, index) in [("a", 1), ("b", 2), ("c", 3)] {
            let matched = exec(r"(?<x>a)|(?<x>b)|(?<x>c)", "", input).expect("alternative");
            assert_eq!((matched.start, matched.end), (0, 1));
            for other in 1..=3 {
                assert_eq!(matched.capture(other), (other == index).then_some((0, 1)));
            }
            assert_eq!(pattern.named_groups()[0].capture(&matched), Some((0, 1)));
        }

        // Nested and scoped alternatives keep one declaration with several
        // indices, and only the taken alternative fills a capture slot.
        let pattern = regex(r"(?<outer>o)(?:(?<x>a)|(?:(?<x>b)|(?<x>c)))", "");
        assert_eq!(pattern.named_groups()[1].indices, vec![2, 3, 4]);
        let matched = exec(r"(?<outer>o)(?:(?<x>a)|(?:(?<x>b)|(?<x>c)))", "", "ob")
            .expect("nested alternative");
        assert_eq!(span(&Some(matched.clone())), Some((0, 2)));
        assert_eq!(matched.capture(2), None);
        assert_eq!(matched.capture(3), Some((1, 2)));
        assert_eq!(matched.capture(4), None);
        assert_eq!(pattern.named_groups()[1].capture(&matched), Some((1, 2)));
        assert_eq!(span(&exec("(?i:(?<x>a)|(?<x>b))", "", "B")), Some((0, 1)));

        // Names that need escapes still compare equal across declarations and
        // backreferences.
        let pattern = regex(r"(?<\u0061>x)|(?<a>y)\k<a>", "");
        assert_eq!(pattern.named_groups()[0].indices, vec![1, 2]);
        assert_eq!(
            span(&exec(r"(?<\u0061>x)|(?<a>y)\k<a>", "", "yy")),
            Some((0, 2))
        );
        let pattern = regex(r"(?<𐓏>x)|(?<\u{104cf}>y)", "u");
        assert_eq!(
            pattern.named_groups(),
            &[NamedGroup {
                name: utf16("𐓏"),
                indices: vec![1, 2],
            }]
        );

        // A named backreference follows the duplicate group that took part,
        // stays empty when none did, and is cleared by repetition.
        assert_eq!(span(&exec(r"(?<x>a)|(?<x>b)\k<x>", "", "bb")), Some((0, 2)));
        assert_eq!(span(&exec(r"(?<x>a)|\k<x>b", "", "b")), Some((0, 1)));
        assert_eq!(
            span(&exec(r"(?:(?<x>a)|(?<x>b))+\k<x>", "", "abb")),
            Some((0, 3))
        );
        assert_eq!(
            span(&exec(r"(?<x>A)|(?<x>B)\k<x>", "i", "BB")),
            Some((0, 2))
        );
        assert_eq!(
            span(&exec(r"(?<x>a)|(?<x>b)\k<x>", "u", "bb")),
            Some((0, 2))
        );
        let matched = exec(r"(?:(?<x>a)|(?<x>b))?", "", "a").expect("optional group");
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(2), None);

        // The capture spans serve as indices for a `d` pattern as well.
        let pattern = regex("(?<x>a)|(?<x>b)", "d");
        let matched = pattern.exec_str("b", 0).expect("match").expect("input");
        assert_eq!(matched.capture(2), Some((0, 1)));
        assert_eq!(pattern.named_groups()[0].capture(&matched), Some((0, 1)));
    }

    #[test]
    fn duplicate_names_in_overlapping_alternatives_are_early_errors() {
        for pattern in [
            r"(?<x>a)(?<x>b)",
            r"(?<x>a(?<x>b))",
            r"(?<x>a|(?<x>b))",
            r"(?<x>(?<x>a)|b)",
            r"(?:(?<x>a)|b)(?:(?<x>c)|d)",
            r"(?<x>a)|(?:(?<x>b)|c)(?<x>d)",
            r"(?=(?<x>a))(?<x>a)",
            r"(?<=(?<x>a))(?<x>a)",
            r"(?!(?<x>a))(?<x>b)",
            r"(?<x>a)(?<x>b)\k<x>",
        ] {
            assert_eq!(
                Regex::new(pattern, "").unwrap_err(),
                CompileError::DuplicateGroupName,
                "{pattern} must be rejected before matching"
            );
        }
        assert_eq!(
            Regex::new(r"(?<x>a)|(?<x>b)\k<y>", "").unwrap_err(),
            CompileError::InvalidNamedBackreference
        );
        assert_eq!(
            Regex::new(r"(?<x>a)|(?<x>b)\k<x", "").unwrap_err(),
            CompileError::InvalidNamedBackreference
        );
    }

    #[test]
    fn named_references_require_a_valid_group_name() {
        // Annex B only treats `\k` as an identity escape when it does not
        // begin a valid `\k<GroupName>` reference. That escape is still an
        // early error when the pattern declares any named capture.
        for pattern in [
            r"\k(?<a>x)",
            r"[\k](?<a>x)",
            r"\kxa(?<a>x)",
            r"(?<a>x)\k",
            r"\k<a b>(?<a>x)",
            r"\k<a(?<a>x)",
            r"\k<a(?<b>x)",
        ] {
            assert_eq!(
                Regex::new(pattern, "").unwrap_err(),
                CompileError::InvalidNamedBackreference,
                "{pattern}"
            );
        }

        // Without named captures the same escapes remain literal, including
        // names that are not valid GroupNames.
        for (pattern, input) in [
            (r"\k", "k"),
            (r"\k<a", "k<a"),
            (r"\k<a-b>", "k<a-b>"),
            (r"\k<1>", "k<1>"),
            (r"\k<>", "k<>"),
            (r"\k<😀>", "k<😀>"),
            (r"\k<\u0061>", "k<a>"),
        ] {
            let length = utf16(input).len();
            assert_eq!(
                span(&exec(pattern, "", input)),
                Some((0, length)),
                "{pattern}"
            );
        }
        assert_eq!(span(&exec(r"[\k<a>]", "", "k")), Some((0, 1)));
        assert_eq!(span(&exec(r"[\k]", "", "k")), Some((0, 1)));

        // Unicode mode rejects the identity escape outright.
        for pattern in [r"\k", r"\k<1>", r"\k<a b>", r"\k<a"] {
            assert_eq!(
                Regex::new(pattern, "u").unwrap_err(),
                CompileError::InvalidUnicodeEscape,
                "{pattern}"
            );
        }
        assert_eq!(
            Regex::new(r"\k<z>", "u").unwrap_err(),
            CompileError::InvalidNamedBackreference
        );

        // Escaped names decode before a reference is resolved.
        assert_eq!(span(&exec(r"(?<a>x)\k<\u0061>", "", "xx")), Some((0, 2)));
        assert_eq!(span(&exec(r"(?<a>x)\k<\u0061>", "u", "xx")), Some((0, 2)));
        assert_eq!(
            span(&exec(r"(?<𐐀>x)\k<\u{10400}>", "u", "xx")),
            Some((0, 2))
        );
    }

    #[test]
    fn malformed_group_name_escapes_report_pinned_errors() {
        // Braced escapes inside a declaration or a reference report the code
        // point error; four-digit escapes report the \u error.
        for pattern in [r"(?<\u{110000}>x)", r"(?<a\u{110000}>x)"] {
            assert_eq!(
                Regex::new(pattern, "").unwrap_err(),
                CompileError::InvalidUnicodeCodePointEscape,
                "{pattern}"
            );
        }
        for pattern in [r"\k<\u{110000}>", r"(?<a>x)\k<\u{110000}>"] {
            assert_eq!(
                Regex::new(pattern, "").unwrap_err(),
                CompileError::InvalidUnicodeCodePointEscape,
                "{pattern}"
            );
        }
        for pattern in [r"(?<\u12>x)", r"(?<a\u12>x)"] {
            assert_eq!(
                Regex::new(pattern, "").unwrap_err(),
                CompileError::InvalidUnicodeEscapeSequence,
                "{pattern}"
            );
        }
        for pattern in [r"\k<\u12>", r"\k<a\u12>"] {
            assert_eq!(
                Regex::new(pattern, "").unwrap_err(),
                CompileError::InvalidUnicodeEscapeSequence,
                "{pattern}"
            );
        }

        // A backslash that does not start a Unicode escape is a syntax error
        // inside a group name, unlike a plain malformed name character.
        for pattern in [
            r"(?<a\x>x)",
            r"\k<a\x>",
            r"\k<a\x>(?<a>x)",
            r"\k<\>",
            r"\k<a\",
        ] {
            assert_eq!(
                Regex::new(pattern, "").unwrap_err(),
                CompileError::InvalidUnicodeEscapeSequence,
                "{pattern}"
            );
        }

        // Lone surrogates are not identifier characters. A reference name
        // they begin is not consumed, so `\k` stays literal without names.
        assert!(Regex::new(r"\k<\ud800>", "").is_ok());
        let pattern = utf16(r"\k<\ud800>");
        let input = [b'k' as u16, b'<' as u16, 0xd800, b'>' as u16];
        assert_eq!(span(&exec_units(&pattern, "", &input)), Some((0, 4)));
        let pattern = utf16(r"\k<\ud801\udc00>");
        let input = utf16("k<𐐀>");
        assert_eq!(span(&exec_units(&pattern, "", &input)), Some((0, 5)));
        assert_eq!(
            Regex::new(r"\k<\ud800>(?<a>x)", "").unwrap_err(),
            CompileError::InvalidNamedBackreference
        );
        assert_eq!(
            Regex::new(r"\k<\ud800>", "u").unwrap_err(),
            CompileError::InvalidUnicodeEscape
        );

        // Declarations reject the same surrogates as invalid names.
        for pattern in [r"(?<\ud800>x)", r"(?<\udc00>x)", r"(?<\u{d800}>x)"] {
            assert_eq!(
                Regex::new(pattern, "").unwrap_err(),
                CompileError::ParenthesesTypeInvalid,
                "{pattern}"
            );
        }
        assert!(Regex::new(r"(?<\ud801\udc00>x)", "").is_ok());
    }

    #[test]
    fn backward_backreferences_consume_toward_the_left() {
        // A backward reference must leave the matcher before the text it
        // consumed. Otherwise an enclosing capture sees an empty span and a
        // term to its left sees the wrong position.
        assert_eq!(span(&exec(r"(?<=(a)\1)b", "", "aab")), Some((2, 3)));
        assert_eq!(span(&exec(r"(?<=(a)\1)b", "", "ab")), Some((1, 2)));
        assert_eq!(span(&exec(r"(?<=(a)\1)b", "", "xb")), None);

        let matched = exec(r"(?<=(x\1)(ab))c", "", "xabc").expect("grouped backward reference");
        assert_eq!((matched.start, matched.end), (3, 4));
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(2), Some((1, 3)));

        let matched = exec(r"(?<=((?:\3|b))(?<=\2(a))(aa)).", "", "aaaax")
            .expect("capture ordering across nested assertions");
        assert_eq!((matched.start, matched.end), (4, 5));
        assert_eq!(matched.capture(1), Some((0, 2)));
        assert_eq!(matched.capture(2), Some((1, 2)));
        assert_eq!(matched.capture(3), Some((2, 4)));

        assert_eq!(span(&exec(r"(?<=\1{2}(a))b", "", "aaab")), Some((3, 4)));
        assert_eq!(span(&exec(r"(?<=\1{2}(a))b", "", "xaab")), None);
        assert_eq!(span(&exec(r"(?<=x\1*(a))b", "", "xaaab")), Some((4, 5)));
        assert_eq!(span(&exec(r"(?<=x\1*(a))b", "", "yaaab")), None);
        let matched = exec(r"(a)?b(?<=\1\1b)", "", "ab").expect("optional group declined");
        assert_eq!((matched.start, matched.end), (1, 2));
        assert_eq!(matched.capture(1), None);
        let matched = exec(r"(a)?b(?<=\1\1b)", "", "aab").expect("leftward reference pair");
        assert_eq!((matched.start, matched.end), (1, 3));
        assert_eq!(matched.capture(1), Some((1, 2)));
        assert_eq!(span(&exec(r"(?<!\1{2}(a))b", "", "xaab")), Some((3, 4)));
        assert_eq!(span(&exec(r"(?<!x\1*(a))b", "", "xaab")), None);

        // Duplicate names share the backwards direction.
        let matched =
            exec(r"(?<=(?<n>a)|(?<n>b))\k<n>", "", "bb").expect("backward named reference");
        assert_eq!((matched.start, matched.end), (1, 2));
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 1)));
        assert_eq!(span(&exec(r"(?<=\k<n>{2}(?<n>a))b", "", "xaab")), None);
        assert_eq!(
            span(&exec(r"(?<=\k<n>{2}(?<n>a)|\k<n>{2}(?<n>b))c", "", "abbc")),
            None
        );
        let matched = exec(r"(?<=x\k<n>*(?<n>a)|x\k<n>*(?<n>b))c", "", "xbc")
            .expect("quantified duplicate reference");
        assert_eq!((matched.start, matched.end), (2, 3));
        assert_eq!(matched.capture(2), Some((1, 2)));

        // References to groups captured by other lookbehind terms.
        let matched = exec(r"(?<=(a)(b))\2\1", "", "abba").expect("reordered references");
        assert_eq!((matched.start, matched.end), (2, 4));
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(2), Some((1, 2)));
        let matched = exec(r"(?<=([ab])+)c", "", "abc").expect("greedy backward class");
        assert_eq!((matched.start, matched.end), (2, 3));
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(span(&exec(r"(?<=(a+))\1", "", "xaaaa")), Some((2, 3)));
    }

    #[test]
    fn quantified_captures_reset_and_backtrack() {
        let matched = exec(r"(?:^(a)|\1(a)|(ab)){2}", "", "aab").expect("capture reset");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((1, 2)));
        assert_eq!(matched.capture(3), None);

        let matched = exec(r"(?:(a)|\1b){2}", "", "ab").expect("empty backreference");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), None);

        let matched = exec(r"(?:(a)|b){3}", "", "aba").expect("last iteration capture");
        assert_eq!(matched.capture(1), Some((2, 3)));
        let matched = exec(r"(?:(a)|b){3}", "", "abb").expect("last iteration without capture");
        assert_eq!(matched.capture(1), None);

        let matched = exec(r"(?:(a)(b)){2}", "", "abab").expect("nested reset");
        assert_eq!(matched.capture(1), Some((2, 3)));
        assert_eq!(matched.capture(2), Some((3, 4)));

        let matched = exec(r"(?:(?<x>a)|(?<x>b)){2}", "", "ab").expect("duplicate reset");
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((1, 2)));

        let matched = exec(r"(?<A>)|(?<A>)*\k<A>", "", "").expect("empty first alternative");
        assert_eq!(matched.capture(1), Some((0, 0)));
        assert_eq!(matched.capture(2), None);

        let matched = exec(r"(?:(?<A>a)|(?<A>b)*)\k<A>", "", "bb").expect("duplicate repeated");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 1)));

        let matched = exec(r"(a*)+", "", "b").expect("empty required iteration");
        assert_eq!(matched.capture(1), Some((0, 0)));
        let matched = exec(r"(a*)*", "", "b").expect("empty optional iteration");
        assert_eq!(matched.capture(1), None);

        let matched = exec(r"(?:(?<x>a)|(?<x>b)\k<x>)+", "", "abba").expect("duplicate backtrack");
        assert_eq!((matched.start, matched.end), (0, 4));
        assert_eq!(matched.capture(1), Some((3, 4)));
        assert_eq!(matched.capture(2), None);
    }

    #[test]
    fn lookaround_captures_follow_backtracking() {
        let matched = exec(r"(a)(?=(b))", "", "ab").expect("lookahead capture");
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(2), Some((1, 2)));

        let matched = exec(r"(?:(?=(a)(b))xy|ab)", "", "ab").expect("failed alternative restores");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), None);

        let matched = exec(r"(?!(a){2}).", "", "ab").expect("negative lookahead clears");
        assert_eq!((matched.start, matched.end), (0, 1));
        assert_eq!(matched.capture(1), None);
        let matched = exec(r"(?!(a)(b)).", "", "abc").expect("negative lookahead retries");
        assert_eq!((matched.start, matched.end), (1, 2));
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), None);

        let matched = exec(r"(?:(?=(?<a>x))y|(?=(?<a>x))x)", "", "x").expect("duplicate lookahead");
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 1)));

        let matched =
            exec(r"(?:(?<=(a))b(\1))+", "", "abaaba").expect("repeated lookbehind capture");
        assert_eq!((matched.start, matched.end), (1, 3));
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(2), Some((2, 3)));

        let matched =
            exec(r"((?<=(\w))x)+", "", "axbx").expect("lookbehind capture across iteration");
        assert_eq!((matched.start, matched.end), (1, 2));
        assert_eq!(matched.capture(1), Some((1, 2)));
        assert_eq!(matched.capture(2), Some((0, 1)));

        let matched = exec(r"(x(?<=(x))y)*z", "", "xyxyz").expect("last iteration lookbehind");
        assert_eq!((matched.start, matched.end), (0, 5));
        assert_eq!(matched.capture(1), Some((2, 4)));
        assert_eq!(matched.capture(2), Some((2, 3)));

        let matched = exec(r"(?<=(?<x>a)|(?<x>b))c", "", "bc").expect("duplicate lookbehind");
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(2), Some((0, 1)));

        let matched = exec(r"(?<=(ab))\1", "", "abab").expect("lookbehind then reference");
        assert_eq!((matched.start, matched.end), (2, 4));
        assert_eq!(matched.capture(1), Some((0, 2)));
    }

    #[test]
    fn scoped_modifiers_override_and_restore() {
        assert_eq!(span(&exec("(?i:a)", "", "A")), Some((0, 1)));
        assert_eq!(span(&exec("(?i:[a-z])", "", "A")), Some((0, 1)));
        assert_eq!(span(&exec("(?i:a)b", "", "Ab")), Some((0, 2)));
        assert_eq!(span(&exec("(?i:a)b", "", "AB")), None);
        assert_eq!(span(&exec("(?i:a(?-i:b)c)", "", "AbC")), Some((0, 3)));
        assert_eq!(span(&exec("(?i:a(?-i:b)c)", "", "ABC")), None);
        assert_eq!(span(&exec("(?m:^a$)", "", "x\na\ny")), Some((2, 3)));
        assert_eq!(span(&exec("(?s:.)", "", "\n")), Some((0, 1)));
        assert_eq!(span(&exec("(?s:.)", "", "x")), Some((0, 1)));
        assert_eq!(span(&exec("(?m:^a$)", "", "a")), Some((0, 1)));
        assert_eq!(span(&exec("(?i:a)+", "", "AaA")), Some((0, 3)));

        let matched = exec("(?i:([a-z]))", "", "A").expect("scoped capture");
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(span(&exec(r"(a)(?i:\1)", "", "aA")), Some((0, 2)));
        assert_eq!(span(&exec("(?<=(?i:a))b", "", "Ab")), Some((1, 2)));
        assert_eq!(span(&exec("(?i:(?<=(?-i:a))b)", "", "Ab")), None);
        assert_eq!(span(&exec("(?i:(?<=(?-i:a))b)", "", "ab")), Some((1, 2)));

        assert_eq!(
            Regex::new("(?ii:a)", "").unwrap_err(),
            CompileError::InvalidModifier
        );
        assert_eq!(
            Regex::new("(?i-i:a)", "").unwrap_err(),
            CompileError::InvalidModifier
        );
        assert_eq!(
            Regex::new("(?-:a)", "").unwrap_err(),
            CompileError::InvalidModifier
        );
        assert_eq!(
            Regex::new("(?u:a)", "").unwrap_err(),
            CompileError::UnrecognizedGroup
        );
        assert_eq!(
            Regex::new("(?i", "").unwrap_err(),
            CompileError::MissingParentheses
        );
        assert_eq!(
            Regex::new("(?i)", "").unwrap_err(),
            CompileError::UnrecognizedGroup
        );
    }

    #[test]
    fn lookbehind_assertions_match_backwards() {
        assert_eq!(span(&exec("(?<=a)b", "", "ab")), Some((1, 2)));
        assert_eq!(span(&exec("(?<=a)b", "", "cb")), None);
        assert_eq!(span(&exec("(?<!a)b", "", "cb")), Some((1, 2)));
        assert_eq!(span(&exec("(?<!a)b", "", "ab")), None);

        let matched = exec("(?<=(a+))b", "", "aaab").expect("variable lookbehind");
        assert_eq!((matched.start, matched.end), (3, 4));
        assert_eq!(matched.capture(1), Some((0, 3)));

        let matched = exec("(?<=(a|b){2})c", "", "abc").expect("backward repetition");
        assert_eq!((matched.start, matched.end), (2, 3));
        assert_eq!(matched.capture(1), Some((0, 1)));

        let matched = exec("(?<=(b|ab))c", "", "abc").expect("alternative order");
        assert_eq!(matched.capture(1), Some((1, 2)));

        let matched = exec("(?<=((a)|(b)))c", "", "abc").expect("nested captures");
        assert_eq!(matched.capture(1), Some((1, 2)));
        assert_eq!(matched.capture(2), None);
        assert_eq!(matched.capture(3), Some((1, 2)));

        let matched = exec("(?<!(a))b", "", "cb").expect("negative lookbehind");
        assert_eq!(matched.capture(1), None);

        assert_eq!(span(&exec("(?<=a*)b", "", "aaab")), Some((3, 4)));
        assert_eq!(span(&exec("(?<=a*?)b", "", "aaab")), Some((3, 4)));
        assert_eq!(span(&exec("(?<=(?<=a)b)c", "", "abc")), Some((2, 3)));
        assert_eq!(span(&exec("(?<=(?=a)a)b", "", "ab")), Some((1, 2)));
        assert_eq!(span(&exec("(?<=😀)b", "u", "😀b")), Some((2, 3)));
        let matched = exec("(?<=(😀))b", "u", "😀b").expect("unicode capture");
        assert_eq!(matched.capture(1), Some((0, 2)));
    }

    #[test]
    fn lookbehind_respects_the_match_budget() {
        let mut pattern = regex("(?<=a*)b", "");
        pattern.set_limits(Limits {
            max_steps: 4,
            max_stack_depth: 64,
        });
        assert_eq!(pattern.exec_str("aaaaab", 0), Err(MatchError::StepLimit));
    }

    #[test]
    fn lookbehind_rejects_quantifiers_and_deep_nesting() {
        assert_eq!(
            Regex::new("(?<=a)+", "").unwrap_err(),
            CompileError::InvalidQuantifier
        );
        assert_eq!(
            Regex::new("(?<=a){2}", "").unwrap_err(),
            CompileError::InvalidQuantifier
        );
        let mut pattern = String::new();
        for _ in 0..300 {
            pattern.push_str("(?:");
        }
        pattern.push('a');
        for _ in 0..300 {
            pattern.push(')');
        }
        assert!(matches!(
            Regex::new(&pattern, ""),
            Err(CompileError::Unsupported("regular expression nesting"))
        ));
    }

    #[test]
    fn deep_plain_capture_chains_are_flat() {
        const DEPTH: usize = 1000;
        let open = "(".repeat(DEPTH);
        let close = ")".repeat(DEPTH);

        let matched = exec(&format!("{open}a{close}"), "", "a").expect("deep body");
        assert_eq!(matched.captures.len(), DEPTH + 1);
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(DEPTH), Some((0, 1)));

        let matched = exec(&format!("{open}{close}"), "", "").expect("deep empty");
        assert_eq!(matched.captures.len(), DEPTH + 1);
        assert_eq!(matched.capture(1), Some((0, 0)));
        assert_eq!(matched.capture(DEPTH), Some((0, 0)));

        let matched = exec(&format!("{open}a{close}\\1"), "", "aa").expect("deep backreference");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(DEPTH), Some((0, 1)));

        let matched = exec(&format!("{open}a{close}+"), "", "aa").expect("deep quantifier");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.capture(1), Some((1, 2)));
        assert_eq!(matched.capture(DEPTH), Some((1, 2)));
    }

    #[test]
    fn plain_captures_wrap_the_entire_inner_repeat() {
        for pattern in [
            "(((b){3}))",
            "((((b){3})){1})",
            "(((b){3})z)",
            "((((b){3})){1}z)",
        ] {
            let matched = exec(pattern, "", "bbbz").unwrap();
            let last = matched.captures.len() - 1;
            assert_eq!(matched.capture(last), Some((2, 3)), "{pattern}");
            for index in 2..last {
                assert_eq!(matched.capture(index), Some((0, 3)), "{pattern}");
            }
        }
        let matched = exec(r"((((a)+)){2})b", "", "aaab").unwrap();
        assert_eq!(matched.capture(2), Some((2, 3)));
        assert_eq!(matched.capture(3), Some((2, 3)));
    }

    #[test]
    fn deep_repeated_capture_chains_are_flat() {
        fn pattern(depth: usize, quantifier: &str) -> String {
            let mut pattern = String::with_capacity(depth * 4 + 1);
            for _ in 0..depth {
                pattern.push('(');
            }
            pattern.push('a');
            for _ in 0..depth {
                pattern.push(')');
                pattern.push_str(quantifier);
            }
            pattern
        }

        // Clearing every capture slot in the nested repeat is charged work,
        // so the structural depth test gets a deliberately larger budget than
        // the default while still remaining finite.
        fn exec_large(pattern: &str, input: &str) -> Option<Match> {
            let mut compiled = regex(pattern, "");
            compiled.set_limits(Limits {
                max_steps: 100_000_000,
                max_stack_depth: Limits::default().max_stack_depth,
            });
            compiled.exec_str(input, 0).expect("matching succeeds")
        }

        const DEPTH: usize = 500;
        let star = pattern(DEPTH, "*");
        let matched = exec_large(&star, "a").expect("deep repeat body");
        assert_eq!(matched.captures.len(), DEPTH + 1);
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(DEPTH), Some((0, 1)));

        let matched = exec_large(&star, "").expect("deep repeat empty");
        assert_eq!(matched.capture(1), None);
        assert_eq!(matched.capture(DEPTH), None);

        let plus = pattern(200, "+");
        assert_eq!(exec_large(&plus, "b"), None);
        let matched = exec_large(&plus, "a").expect("plus body");
        assert_eq!(matched.capture(1), Some((0, 1)));
        assert_eq!(matched.capture(200), Some((0, 1)));

        let boundary = pattern(MAX_NESTED_REPEAT_LEVELS + 1, "*");
        let matched = exec_large(&boundary, "a").expect("boundary body");
        assert_eq!(matched.capture(MAX_NESTED_REPEAT_LEVELS + 1), Some((0, 1)));

        let beyond = pattern(MAX_NESTED_REPEAT_LEVELS + 2, "*");
        assert!(matches!(
            Regex::new(&beyond, ""),
            Err(CompileError::Unsupported("nested repeat depth"))
        ));
        let beyond_nonempty = pattern(600, "*");
        assert!(matches!(
            Regex::new(&beyond_nonempty, ""),
            Err(CompileError::Unsupported("nested repeat depth"))
        ));
    }

    #[test]
    fn deep_complex_capture_chains_stay_bounded() {
        let mut pattern = "(".repeat(300);
        pattern.push('a');
        pattern.push_str(&"b)".repeat(300));
        assert!(matches!(
            Regex::new(&pattern, ""),
            Err(CompileError::Unsupported("regular expression nesting"))
        ));
    }

    #[test]
    fn lookahead_assertions_keep_atomic_captures_and_backreferences() {
        let matched = exec("(?=(a+))a", "", "aa").expect("positive lookahead");
        assert_eq!((matched.start, matched.end), (0, 1));
        assert_eq!(matched.captures, vec![Some((0, 1)), Some((0, 2))]);

        assert_eq!(span(&exec("(?=(a+))a\\1", "", "aaa")), None);

        let matched = exec("(?=(a+))\\1", "", "aaa").expect("lookahead backreference");
        assert_eq!((matched.start, matched.end), (0, 3));
        assert_eq!(matched.captures[1], Some((0, 3)));

        let matched = exec("(?!(a)b)(a)c", "", "ac").expect("negative lookahead");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.captures, vec![Some((0, 2)), None, Some((0, 1))]);

        let matched = exec("(?!(a+))", "", "aaa").expect("negative lookahead at end");
        assert_eq!((matched.start, matched.end), (3, 3));
        assert_eq!(matched.captures, vec![Some((3, 3)), None]);

        let matched = exec("(?=(a|ab))ab", "", "ab").expect("atomic alternative");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.captures[1], Some((0, 1)));

        assert_eq!(span(&exec("(?!a)b", "", "ab")), Some((1, 2)));
        assert_eq!(span(&exec("(?=)a", "", "a")), Some((0, 1)));

        let matched = exec("(?:(?=(a))a)+", "", "aa").expect("repeated lookahead");
        assert_eq!((matched.start, matched.end), (0, 2));
        assert_eq!(matched.captures[1], Some((1, 2)));

        let matched = exec("(?=(a)\\1)", "", "aa").expect("backreference in lookahead");
        assert_eq!((matched.start, matched.end), (0, 0));
        assert_eq!(matched.captures[1], Some((0, 1)));

        let matched = exec("(?!(a)\\1)", "", "aa").expect("negative backreference");
        assert_eq!((matched.start, matched.end), (1, 1));
        assert_eq!(matched.captures[1], None);
    }

    #[test]
    fn lookahead_respects_the_match_budget() {
        let mut pattern = regex("(?!(a+))", "");
        pattern.set_limits(Limits {
            max_steps: 2,
            max_stack_depth: 64,
        });
        assert_eq!(pattern.exec_str("aaaa", 0), Err(MatchError::StepLimit));
    }

    #[test]
    fn empty_iterations_terminate() {
        assert_eq!(span(&exec("(a?)*", "", "b")), Some((0, 0)));
        assert_eq!(span(&exec("(a*)*b", "", "aaab")), Some((0, 4)));
        assert_eq!(span(&exec("(?:)*", "", "x")), Some((0, 0)));
    }

    #[test]
    fn limits_fail_explicitly() {
        let mut step_limited = regex("a*", "");
        step_limited.set_limits(Limits {
            max_steps: 3,
            max_stack_depth: 64,
        });
        assert_eq!(
            step_limited.exec_str("aaaaaaaa", 0),
            Err(MatchError::StepLimit)
        );

        let mut stack_limited = regex("^(a)*$", "");
        stack_limited.set_limits(Limits {
            max_steps: 1_000_000,
            max_stack_depth: 8,
        });
        assert_eq!(
            stack_limited.exec_str("aaaaaaaa", 0),
            Err(MatchError::StackLimit)
        );
    }

    #[test]
    fn work_budget_is_shared_across_start_positions() {
        let pattern = regex("ab", "");
        let input: Vec<u16> = format!("{}ab", "a".repeat(40)).encode_utf16().collect();
        let (matched, steps) = pattern.steps_for(&input, 0).expect("search");
        assert!(matched.is_some());
        // Every failed offset runs at least the two literals, so the successful
        // search costs more than one attempt and must fit in one total budget.
        assert!(steps > 40, "steps={steps}");

        let mut limited = pattern.clone();
        limited.set_limits(Limits {
            max_steps: steps,
            max_stack_depth: 64,
        });
        assert!(limited.exec(&input, 0).expect("budget exact").is_some());
        limited.set_limits(Limits {
            max_steps: steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(limited.exec(&input, 0), Err(MatchError::StepLimit));
    }

    #[test]
    fn backreference_and_capture_reset_work_is_charged() {
        let body_units: Vec<u16> = "a".repeat(24).encode_utf16().collect();
        let body = regex(r"(.{24})", "");
        let (_, body_steps) = body.steps_for(&body_units, 0).expect("body search");

        let pair_units: Vec<u16> = "a".repeat(48).encode_utf16().collect();
        let pair = regex(r"(.{24})\1", "");
        let (matched, pair_steps) = pair.steps_for(&pair_units, 0).expect("reference search");
        assert!(matched.is_some());
        assert!(
            pair_steps >= body_steps + 24,
            "body={body_steps} pair={pair_steps}"
        );

        let mut limited = pair.clone();
        limited.set_limits(Limits {
            max_steps: pair_steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(limited.exec(&pair_units, 0), Err(MatchError::StepLimit));

        let with_captures = regex(r"(?:(a)|(b)|(c)|(d)){2}", "");
        let caps_units = utf16("ad");
        let (matched, cap_steps) = with_captures
            .steps_for(&caps_units, 0)
            .expect("capture search");
        assert!(matched.is_some());
        let plain = regex(r"(?:(?:a)|(?:b)|(?:c)|(?:d)){2}", "");
        let (plain_match, plain_steps) = plain.steps_for(&caps_units, 0).expect("plain search");
        assert!(plain_match.is_some());
        assert!(
            cap_steps >= plain_steps + 4,
            "plain={plain_steps} caps={cap_steps}"
        );

        let mut limited = with_captures.clone();
        limited.set_limits(Limits {
            max_steps: cap_steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(limited.exec(&caps_units, 0), Err(MatchError::StepLimit));
    }

    #[test]
    fn repeated_lookarounds_are_bounded_by_the_search_budget() {
        let pattern = regex("(?=(a+))*b", "");
        let input = utf16("aaaaaab");
        let (matched, steps) = pattern.steps_for(&input, 0).expect("lookahead search");
        assert_eq!(span(&matched), Some((6, 7)));
        assert!(steps > 10, "steps={steps}");

        let mut limited = pattern.clone();
        limited.set_limits(Limits {
            max_steps: steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(limited.exec(&input, 0), Err(MatchError::StepLimit));

        let mut tiny = pattern.clone();
        tiny.set_limits(Limits {
            max_steps: 8,
            max_stack_depth: 64,
        });
        assert_eq!(tiny.exec(&input, 0), Err(MatchError::StepLimit));

        // Nested lookaheads re-scan the same run on each outer attempt; they
        // must still stop at the shared budget.
        let nested = regex("(?=(?=(?=(a+))))a+", "");
        let run = utf16("aaaaaaaa");
        let (matched, steps) = nested.steps_for(&run, 0).expect("nested lookahead");
        assert_eq!(span(&matched), Some((0, 8)));
        let mut limited = nested.clone();
        limited.set_limits(Limits {
            max_steps: steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(limited.exec(&run, 0), Err(MatchError::StepLimit));

        // Backward assertions inside a repeat are re-evaluated on every pass.
        let backward = regex("(?:(?<=(a))a)*b", "");
        let run = utf16("aaab");
        let (matched, steps) = backward.steps_for(&run, 0).expect("nested lookbehind");
        assert_eq!(span(&matched), Some((1, 4)));
        let mut limited = backward.clone();
        limited.set_limits(Limits {
            max_steps: steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(limited.exec(&run, 0), Err(MatchError::StepLimit));
    }

    #[test]
    fn prefilter_spans_are_conservative_and_match_the_slow_path() {
        let cases: &[(&str, &str, &str)] = &[
            ("^abc", "", "xabc"),
            ("^abc", "m", "xabc\nabc"),
            ("^", "m", "a\nb"),
            ("^$", "m", "a\n\nb"),
            ("ab", "", "aab"),
            ("a|b", "", "cba"),
            ("^(a|b)", "", "ba"),
            ("(?:ab|cd)", "", "xxcdyy"),
            ("(?=a)a", "", "ba"),
            ("a+", "", "baaa"),
            ("a?b", "", "ab"),
            ("a|", "", "b"),
            ("[a]b", "", "xb"),
            ("(?i:a)b", "", "Ab"),
            ("(?:(?<x>a)|(?<x>b))c", "", "bbc"),
            ("(?<=x)a", "", "xa"),
            ("\\babc", "", "xabc"),
            ("(a)\\1", "", "aa"),
            ("é", "i", "xÉ"),
            ("😀x", "u", "a😀x"),
            ("😀x", "", "a😀x"),
            ("\\S+", "u", "\u{10000}ab"),
            ("^a", "u", "a\nb"),
            ("^a", "mu", "x\na"),
            ("a$", "", "ba"),
            ("$", "m", "a\nb"),
            ("(?:^a|b)c", "", "bc"),
            ("((?:^a))", "", "xa"),
            ("(?m:^a)", "", "ba"),
            ("(?:^){2}a", "", "a"),
            ("a{2}", "", "xaa"),
            ("(?:a|b){2}", "", "xba"),
            ("(?:a|){2}b", "", "b"),
            ("(?<x>a)+b", "", "aab"),
            ("a", "y", "ba"),
            ("^a", "y", "ab"),
            ("a", "g", "ba"),
        ];

        for &(pattern, flags, input) in cases {
            let compiled = regex(pattern, flags);
            let units = utf16(input);
            for start in 0..=units.len() {
                let fast = compiled.exec_from(&units, start);
                let slow = compiled.exec_from_without_prefilter(&units, start);
                assert_eq!(
                    fast, slow,
                    "pattern {pattern:?} flags {flags:?} input {input:?} start {start}"
                );
            }
        }
    }

    #[test]
    fn prefilter_selects_only_provable_starts() {
        assert_eq!(regex("^a", "").prefilter_kind(), PrefilterKind::Start);
        assert_eq!(regex("^a", "m").prefilter_kind(), PrefilterKind::Start);
        assert_eq!(regex("^a", "u").prefilter_kind(), PrefilterKind::Start);
        assert_eq!(regex("((^a))", "").prefilter_kind(), PrefilterKind::Start);
        assert_eq!(regex("ab", "").prefilter_kind(), PrefilterKind::Literal);
        for pattern in [
            "a|b",
            "(?=a)a",
            "a{2}",
            "[a]b",
            "a?b",
            "a*b",
            "(?:(?<x>a))?b",
        ] {
            assert_eq!(
                regex(pattern, "").prefilter_kind(),
                PrefilterKind::First,
                "{pattern}"
            );
        }

        for pattern in [
            "a*",
            "a|",
            "(?i:a)b",
            "(?:a|){2}b",
            "(?m:^a)",
            "\\1(a)",
            "$",
        ] {
            assert_eq!(
                regex(pattern, "").prefilter_kind(),
                PrefilterKind::None,
                "{pattern}"
            );
        }
    }

    #[test]
    fn regex_is_sync() {
        fn assert_sync<T: Sync>() {}
        assert_sync::<Regex>();
    }

    #[test]
    fn prefilter_counters_track_skips_and_candidates() {
        let pattern = regex("abc", "g");
        pattern.reset_prefilter_stats();
        let matched = pattern.exec_from(&utf16("xxabc"), 0).unwrap();
        assert!(matched.is_some());
        let stats = pattern.prefilter_stats();
        assert_eq!(stats.searches, 1);
        assert_eq!(stats.skipped, 2);
        assert_eq!(stats.candidates, 1);
        assert_eq!(stats.exhausted, 0);

        let none = regex("a|", "");
        none.reset_prefilter_stats();
        none.exec_from(&utf16("b"), 0).unwrap();
        assert_eq!(none.prefilter_stats(), PrefilterStats::default());

        let anchored = regex("^abc", "g");
        anchored.reset_prefilter_stats();
        anchored.exec_from(&utf16("xabc"), 1).unwrap();
        let stats = anchored.prefilter_stats();
        assert_eq!(stats.searches, 1);
        assert_eq!(stats.skipped, 0);
        assert_eq!(stats.candidates, 0);

        let mut limited = regex("a|b", "g");
        limited.set_limits(Limits {
            max_steps: 2,
            max_stack_depth: 64,
        });
        limited.reset_prefilter_stats();
        assert_eq!(
            limited.exec_from(&utf16("xxxx"), 0),
            Err(MatchError::StepLimit)
        );
        let stats = limited.prefilter_stats();
        assert_eq!(stats.exhausted, 1);
        assert_eq!(stats.skipped, 2);
    }

    #[test]
    fn jit_prefilter_counters_track_skips() {
        let mut pattern = regex("abc", "g");
        pattern.set_jit_enabled(true);
        pattern.reset_prefilter_stats();
        pattern.reset_jit_stats();
        let matched = pattern.exec_from(&utf16("xxabc"), 0).unwrap();
        assert!(matched.is_some());
        let stats = pattern.prefilter_stats();
        assert_eq!(stats.searches, 1);
        assert_eq!(stats.skipped, 2);
        assert_eq!(stats.candidates, 1);
        assert_eq!(pattern.jit_stats().work, 6);

        let mut none = regex("[^a]", "g");
        none.set_jit_enabled(true);
        none.reset_prefilter_stats();
        none.exec_from(&utf16("b"), 0).unwrap();
        assert_eq!(none.prefilter_stats(), PrefilterStats::default());
    }

    #[test]
    fn prefilter_reduces_failed_prefix_work() {
        let anchored = regex("^a", "");
        let failed = utf16(&format!("{}a", "x".repeat(200)));
        let (matched, steps) = anchored.steps_for(&failed, 0).expect("anchored search");
        assert!(matched.is_none());
        assert!(steps < 10, "anchored steps={steps}");

        let literal = regex("a", "");
        let late = utf16(&format!("{}a", "x".repeat(200)));
        let (matched, steps) = literal.steps_for(&late, 0).expect("literal search");
        assert_eq!(span(&matched), Some((200, 201)));
        // The scan charges one unit per skipped position and the match is
        // still found in one linear pass.
        assert!(steps < 220, "literal steps={steps}");
    }

    #[test]
    fn latin1_search_matches_utf16_search() {
        for (pattern, flags) in [
            ("abc", "g"),
            ("a|b", "g"),
            ("^abc", "g"),
            ("^abc", "gm"),
            ("abc", "y"),
            ("(a)b", "g"),
        ] {
            let compiled = regex(pattern, flags);
            let text = "xx\nabcxxab";
            let bytes = text.as_bytes();
            let units = utf16(text);
            for last_index in 0..=bytes.len() + 1 {
                assert_eq!(
                    compiled.exec_latin1(bytes, last_index),
                    compiled.exec(&units, last_index),
                    "{pattern} {flags} lastIndex {last_index}"
                );
            }
        }
    }

    #[test]
    fn prefilter_measurements() {
        use std::time::Instant;

        let cases = [
            ("aaaaaaaab", format!("{}b", "a".repeat(2000))),
            ("^aaaaaaaab", format!("{}b", "a".repeat(2000))),
        ];
        for (pattern, text) in cases {
            let units = utf16(&text);
            let with_prefilter = regex(pattern, "");
            let mut without_prefilter = with_prefilter.clone();
            without_prefilter.program.prefilter = prefilter::Plan::None;
            with_prefilter.reset_prefilter_stats();

            let (matched_with, steps_with) =
                with_prefilter.steps_for(&units, 0).expect("fast search");
            let (matched_without, steps_without) =
                without_prefilter.steps_for(&units, 0).expect("slow search");
            assert_eq!(matched_with.is_some(), matched_without.is_some());
            let stats = with_prefilter.prefilter_stats();
            assert!(stats.candidates < 10, "candidates={}", stats.candidates);
            assert!(
                steps_with < steps_without / 4,
                "pattern={pattern} with={steps_with} without={steps_without}"
            );

            let iterations = 20;
            let start = Instant::now();
            for _ in 0..iterations {
                let _ = with_prefilter.find(&units).expect("fast repeat");
            }
            let with_time = start.elapsed();
            let start = Instant::now();
            for _ in 0..iterations {
                let _ = without_prefilter.find(&units).expect("slow repeat");
            }
            let without_time = start.elapsed();
            println!(
                "prefilter measurement: pattern={pattern} steps with={steps_with} without={steps_without} candidates={} time with={with_time:?} without={without_time:?}",
                stats.candidates
            );
        }
    }

    #[test]
    fn codegen_is_off_by_default_and_opt_in() {
        let mut pattern = regex("abc", "");
        assert!(!pattern.codegen_requested());
        assert!(!pattern.codegen_ready());
        assert_eq!(pattern.last_execution(), JitExecution::Reference);
        pattern.exec_from(&utf16("abc"), 0).unwrap();
        assert_eq!(pattern.last_execution(), JitExecution::Reference);

        pattern.set_codegen_enabled(true);
        assert!(pattern.codegen_requested());
        assert!(pattern.codegen_ready());
        let summary = pattern.codegen_summary().expect("summary");
        assert_eq!(summary.width, CodegenWidth::Utf16);
        assert_eq!(summary.atoms, 3);
        assert_eq!(summary.min_units, 3);

        pattern.reset_codegen_stats();
        let matched = pattern.exec_from(&utf16("xabc"), 0).unwrap();
        assert_eq!(span(&matched), Some((1, 4)));
        assert_eq!(pattern.last_execution(), JitExecution::CodegenArm64);
        let stats = pattern.codegen_stats();
        assert_eq!(stats.searches, 1);
        assert_eq!(stats.matches, 1);
        assert!(stats.work > 0);
        assert_eq!(pattern.execution_stats().codegen, 1);

        pattern.set_codegen_enabled(false);
        assert!(!pattern.codegen_requested());
        assert!(!pattern.codegen_ready());
        assert!(pattern.codegen_summary().is_none());

        let mut capture = regex("(a)", "");
        capture.set_codegen_enabled(true);
        let summary = capture.codegen_summary().expect("capture summary");
        assert_eq!(summary.group_count, 1);
        assert_eq!(summary.entry_bytes, 32);
    }

    #[test]
    fn codegen_matches_bytecode_on_supported_corpus() {
        let cases: &[(&str, &[&str])] = &[
            ("abc", &["abc", "xabc", "ab", ""]),
            ("^abc", &["abc", "xabc", ""]),
            ("abc$", &["abc", "abcx", ""]),
            ("^abc$", &["abc", "xabc", ""]),
            ("[a-c]{2}", &["ab", "cd", "a", ""]),
            ("a{0,3}", &["b", "ab", "aaab", "aaaab", ""]),
            ("a{0,3}$", &["", "aaa", "aaab"]),
            ("a{2}b", &["aab", "ab", "aaab"]),
            ("a|b", &["a", "b", "c", ""]),
            ("a|", &["", "a"]),
            ("|a", &["", "a"]),
            ("(?:ab|a)c", &["ac", "abc", "c"]),
            ("a{0,3}b", &["b", "ab", "aaab", "aaaab", "aaacb"]),
            ("a{0,3}ab", &["aaab", "ab", "aab", "aaacb"]),
            ("a{0,3}?b", &["b", "ab", "aaab", "aaaab"]),
            ("(?:a{0,2}){2}", &["", "a", "aa", "aaa", "aaaa"]),
            ("(?:a|b){2}", &["aa", "ab", "ba", "bb", "a"]),
            ("(?:|a)b", &["b", "ab", "a"]),
            ("(a)", &["a", "b", ""]),
            ("(a)(b)", &["ab", "a", "abc"]),
            ("(a|b)c", &["ac", "bc", "c", "abc"]),
            ("(a)?b", &["b", "ab", "aab"]),
            ("(a){2,3}", &["aa", "aaa", "a", "aaaa"]),
            ("(a|(b))c", &["ac", "bc", "c", "abc"]),
            ("(a{0,2})b", &["aab", "ab", "b", "aaab"]),
            ("(a|)b", &["b", "ab", "a"]),
            ("(a|b){2}", &["aa", "ab", "ba", "bb", "a"]),
            ("(?:(a){0,2}){2}", &["", "a", "aa", "aaa", "aaaa"]),
            ("a*", &["", "a", "aaa", "b"]),
            ("a+", &["", "a", "aaa", "b"]),
            ("a*?", &["", "a", "aaa"]),
            ("a+?", &["", "a", "aaa"]),
            ("[a-c]*", &["", "ab", "d", "abc"]),
            (".*", &["", "a", "\n", "ab"]),
            ("a*b", &["b", "ab", "aaab", "aaac"]),
            ("a+b", &["ab", "aaab", "b"]),
            ("a*?b", &["b", "ab", "aaab"]),
            ("a+?b", &["ab", "aaab", "b"]),
            ("(a*)b", &["b", "ab", "aaab"]),
            ("(a+)b", &["ab", "aaab", "b"]),
            ("(a*)", &["", "a", "aaa"]),
            ("\\babc\\b", &["abc", " abc ", "xabc", ""]),
            ("(a)\\1", &["aa", "a", "ab", "aaa"]),
            ("(a)(b)\\2\\1", &["abba", "abab", "ab"]),
            ("(a)?\\1", &["", "a", "aa"]),
            ("(a*)\\1", &["", "a", "aa", "aaaa"]),
            ("(?<x>a)\\k<x>", &["aa", "a", "ab"]),
            ("(?:a|b|c)d", &["ad", "bd", "cd", "dd", ""]),
            ("(?:[a-c]|x|y)z", &["az", "bz", "cz", "xz", "yz", "wz"]),
            ("(?:foo|bar|baz)", &["foo", "bar", "baz", "qux", ""]),
            ("(?:cat|dog)(?:s)?", &["cat", "cats", "dog", "dogs", "dodo"]),
            ("(a)|(b)", &["a", "b", "c"]),
            ("(?=a)a|b", &["a", "b", "c"]),
            ("(?:a?){2}b", &["b", "ab", "aab", "aaab"]),
            ("(?:){2}a", &["a"]),
            ("(?:a*){2}b", &["b", "ab", "aaab", "aaaab"]),
            (".b", &["ab", "\nb", "b"]),
            ("[^a]b", &["bb", "ab", "cb"]),
            ("", &["", "a"]),
            ("^$", &["", "a"]),
        ];
        for (pattern, inputs) in cases {
            let mut codegen = regex(pattern, "");
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern}");
            let mut bytecode = regex(pattern, "");
            bytecode.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                for start in 0..=units.len() {
                    assert_eq!(
                        codegen.exec_from(&units, start),
                        bytecode.exec_from(&units, start),
                        "{pattern} input {input:?} start {start}"
                    );
                }
            }
        }
    }

    #[test]
    fn codegen_falls_back_for_unsupported_patterns() {
        for (pattern, flags, inputs) in [
            ("é", "i", &["é", "É", "e"][..]),
            ("(a)\\1", "i", &["aa", "aA", "ab"][..]),
            ("😀", "u", &["😀", "a"][..]),
            ("(?=😀)😀", "u", &["😀", "a"][..]),
            ("a{17}", "", &["aaaaaaaaaaaaaaaaa", "a"][..]),
            ("(?<=a|bc)d", "", &["abd", "bcd", "d"][..]),
            ("µ", "i", &["µ", "μ", "m", "M"][..]),
            ("μ", "i", &["µ", "μ", "m", "M"][..]),
            ("ÿ", "i", &["ÿ", "Ÿ", "y", "Y"][..]),
            ("Ÿ", "i", &["ÿ", "Ÿ", "y", "Y"][..]),
            ("(?<=a|)b", "", &["b", "ab"][..]),
            ("(?=a*)b", "", &["b", "ab"][..]),
            ("((a)?)?b", "", &["b", "ab"][..]),
            ("(?:(a*)(b*))?c", "", &["c", "abc", "ac"][..]),
            ("(?<=a*)b", "", &["ab", "b"][..]),
            ("(?=(?=a)a)a", "", &["a", "b"][..]),
            ("(?=(a)\\1)b", "", &["aab", "b"][..]),
            ("(a)*", "", &["a", "aaa"][..]),
            ("(?:ab)*", "", &["ab", "abab", "a"][..]),
            ("(a|b)*", "", &["ab", "ba", "c"][..]),
            ("(?:a*)*", "", &["a", "aaa", ""][..]),
        ] {
            let mut codegen = regex(pattern, flags);
            codegen.set_codegen_enabled(true);
            assert!(!codegen.codegen_ready(), "{pattern}");
            let mut reference = regex(pattern, flags);
            reference.set_bytecode_enabled(true);
            for input in inputs {
                let units = utf16(input);
                for start in 0..=units.len() {
                    assert_eq!(
                        codegen.exec_from(&units, start),
                        reference.exec_from(&units, start),
                        "{pattern} input {input:?} start {start}"
                    );
                }
            }
            assert!(codegen.codegen_stats().fallbacks > 0, "{pattern}");
        }
    }

    #[test]
    fn codegen_budget_limits_match_the_outcome() {
        let mut codegen = regex("aaaa", "");
        codegen.set_codegen_enabled(true);
        assert!(codegen.codegen_ready());
        codegen.set_limits(Limits {
            max_steps: 1,
            max_stack_depth: 64,
        });
        codegen.reset_codegen_stats();
        assert_eq!(codegen.exec_str("aaaa", 0), Err(MatchError::StepLimit));
        assert_eq!(codegen.last_execution(), JitExecution::CodegenArm64);
        assert_eq!(codegen.codegen_stats().exhausted, 1);

        codegen.set_limits(Limits {
            max_steps: 100,
            max_stack_depth: 64,
        });
        assert_eq!(span(&codegen.exec_str("aaaa", 0).unwrap()), Some((0, 4)));

        let mut star = regex("a*", "");
        star.set_codegen_enabled(true);
        star.set_limits(Limits {
            max_steps: 4,
            max_stack_depth: 64,
        });
        assert_eq!(star.exec_str("aaa", 0), Err(MatchError::StepLimit));
        star.set_limits(Limits {
            max_steps: 6,
            max_stack_depth: 64,
        });
        assert_eq!(span(&star.exec_str("aaa", 0).unwrap()), Some((0, 3)));
    }

    #[test]
    fn codegen_captures_with_sticky_and_global_offsets() {
        for flags in ["g", "y"] {
            let mut codegen = regex("(a)(b)?", flags);
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready());
            let mut reference = regex("(a)(b)?", flags);
            reference.set_bytecode_enabled(true);
            let input = utf16("xabxab");
            for last_index in 0..=input.len() + 1 {
                assert_eq!(
                    codegen.exec(&input, last_index),
                    reference.exec(&input, last_index),
                    "{flags} lastIndex {last_index}"
                );
            }
        }
    }

    #[test]
    fn codegen_ascii_case_insensitive() {
        let cases: &[(&str, &str, &[&str])] = &[
            ("abc", "i", &["abc", "AbC", "xABC", "ABD", ""]),
            ("[a-c]+", "i", &["AbC", "ABC", "d", ""]),
            ("[^a]", "i", &["A", "b", ""]),
            ("(a)b", "i", &["Ab", "aB", "AB", "ac"]),
            ("\\babc\\b", "i", &["AbC", "xABC", " abc "]),
            ("^a", "im", &["A", "x\nA", "b"]),
        ];
        for (pattern, flags, inputs) in cases {
            let mut codegen = regex(pattern, flags);
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern} {flags}");
            let mut reference = regex(pattern, flags);
            reference.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                for start in 0..=units.len() {
                    assert_eq!(
                        codegen.exec_from(&units, start),
                        reference.exec_from(&units, start),
                        "{pattern} {flags} input {input:?} start {start}"
                    );
                }
            }
        }
    }

    #[test]
    fn codegen_backreferences_with_sticky_and_global_offsets() {
        for flags in ["g", "y"] {
            let mut codegen = regex("(a*)\\1", flags);
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready());
            let mut reference = regex("(a*)\\1", flags);
            reference.set_bytecode_enabled(true);
            let input = utf16("aaaa x aaaa");
            for last_index in 0..=input.len() + 1 {
                assert_eq!(
                    codegen.exec(&input, last_index),
                    reference.exec(&input, last_index),
                    "{flags} lastIndex {last_index}"
                );
            }
        }

        let mut backref = regex("(a)\\1", "");
        backref.set_codegen_enabled(true);
        backref.reset_codegen_stats();
        let (matched, steps) = backref.steps_for(&utf16("aa"), 0).unwrap();
        assert!(matched.is_some());
        assert_eq!(backref.codegen_stats().work, 4);
        assert_eq!(steps, 5);
    }

    #[test]
    fn codegen_fixed_width_assertions() {
        let cases: &[(&str, &str, &[&str])] = &[
            ("(?=a)a", "", &["a", "b", "aa"]),
            ("(?!a)b", "", &["b", "ab", "bb"]),
            ("(?<=a)b", "", &["ab", "bb", "aab"]),
            ("(?<!a)b", "", &["bb", "ab", "cb"]),
            ("(?=ab)abc", "", &["abc", "ab", "xabc"]),
            ("(?<=ab)c", "", &["abc", "xabc", "ab"]),
            ("(?=(a))a", "", &["a", "b"]),
            ("(?!(a))b", "", &["b", "ab"]),
            ("(?<=(a))b", "", &["ab", "cb"]),
            ("(?<!(a))b", "", &["cb", "ab"]),
            ("(?=(?:ab){2})abab", "", &["abab", "ab", "xabab"]),
            ("(?<=^a)b", "", &["ab", "xab"]),
            ("(?=\\babc)abc", "", &["abc", "xabc"]),
            ("(?=a|b)[ab]", "", &["a", "b", "c", ""]),
            ("cat|car|can", "", &["cat", "car", "can", "cab", "ca", ""]),
            ("Ω|Ψ|Φ", "", &["Ω", "Ψ", "Φ", "α", ""]),
            ("(?:cat|car|can)", "", &["cat", "car", "can", "cab"]),
            ("a|ab", "", &["a", "ab", "b"]),
            ("ab|a", "", &["a", "ab", "b"]),
            ("(?!a|b)c", "", &["cc", "ac", "bc"]),
            ("(?<=a|b)c", "", &["ac", "bc", "cc"]),
            ("(?<!a|b)c", "", &["cc", "ac", "bc"]),
            ("(?=ab|cd)..", "", &["ab", "cd", "ad"]),
            ("(?<=ab|cd)e", "", &["abe", "cde", "ace"]),
            ("(?=(a)|(b))[ab]", "", &["a", "b", "c"]),
            ("(?!(a)|(b))c", "", &["cc", "ac", "bc"]),
            ("(?=a|b)[ab]", "i", &["A", "b", "c"]),
            ("(?=ab|ac)ac", "", &["ac", "ab", "ad", ""]),
            ("(?=ab|ac)ab", "", &["ab", "ac", "ad"]),
            ("(?<=ab|ac)e", "", &["ace", "abe", "ade"]),
            ("(?=(ab)|(ac))ac", "", &["ac", "ab", "ad"]),
            ("(?<=(ab)|(ac))e", "", &["ace", "abe", "ade"]),
            ("(?!ab|ac)ad", "", &["ad", "ac", "ab"]),
            ("(?=^|$)a", "", &["a", "ba", ""]),
            ("(?=ab|ac)ac", "i", &["AC", "AB", "AD"]),
            ("(?=a|ab)a", "", &["a", "ab", "b"]),
            ("(?=ab|a)a", "", &["a", "ab", "b"]),
            ("(?=a|bc)a", "", &["a", "bc", "b"]),
            ("(?=(a)|(ab))a", "", &["a", "ab", "b"]),
            ("(?=(ab)|(a))a", "", &["a", "ab", "ac"]),
            ("(?!a|ab)b", "", &["b", "ab", "ac"]),
            ("(?!ab|a)c", "", &["c", "ac", "ab"]),
            ("(?=a|)b", "", &["b", "ab", ""]),
            ("(?=ab|a)a", "i", &["A", "AB", "B"]),
        ];
        for (pattern, flags, inputs) in cases {
            let mut codegen = regex(pattern, flags);
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern} {flags}");
            let mut reference = regex(pattern, flags);
            reference.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                for start in 0..=units.len() {
                    assert_eq!(
                        codegen.exec_from(&units, start),
                        reference.exec_from(&units, start),
                        "{pattern} {flags} input {input:?} start {start}"
                    );
                }
            }
        }

        for flags in ["g", "y"] {
            let mut codegen = regex("(?=(a))a", flags);
            codegen.set_codegen_enabled(true);
            let mut reference = regex("(?=(a))a", flags);
            reference.set_bytecode_enabled(true);
            let input = utf16("xaxa");
            for last_index in 0..=input.len() + 1 {
                assert_eq!(
                    codegen.exec(&input, last_index),
                    reference.exec(&input, last_index),
                    "{flags} lastIndex {last_index}"
                );
            }
        }

        let mut assertion = regex("(?=a)a", "");
        assertion.set_codegen_enabled(true);
        assertion.reset_codegen_stats();
        let (matched, steps) = assertion.steps_for(&utf16("a"), 0).unwrap();
        assert!(matched.is_some());
        assert_eq!(assertion.codegen_stats().work, 4);
        assert_eq!(steps, 5);
    }

    #[test]
    fn codegen_nested_optional_captures() {
        let cases: &[(&str, &[&str])] = &[
            ("(a)?b", &["b", "ab", "aab", "a", ""]),
            ("((a)?b)?c", &["c", "bc", "abc", "ab", "ac", ""]),
            ("(a)?(b)?c", &["c", "ac", "bc", "abc", "ab"]),
            ("(?:(a)?(b)?)?c", &["c", "ac", "bc", "abc", "b"]),
            ("((a)|(b))?c", &["c", "ac", "bc", "cc"]),
            ("(?:(a)?){2}b", &["b", "ab", "aab", "aaab"]),
            ("(a{0,2})?b", &["b", "ab", "aab", "aaab"]),
            ("(a*)?b", &["b", "ab", "aab", "aaab"]),
            ("(a?)?b", &["b", "ab", "aab"]),
            ("(a{0,3})?b", &["b", "ab", "aab", "aaab"]),
            ("(?:a{0,2})?b", &["b", "ab", "aab"]),
            ("(a|)?b", &["b", "ab", "a"]),
            ("(a*|b)?c", &["c", "ac", "bc", "aac"]),
            ("((a*))?b", &["b", "ab", "aab"]),
            ("(a{0,2}){0,2}b", &["b", "ab", "aab", "aaaab"]),
            ("(?:(a)?b){0,2}c", &["c", "bc", "abc", "abbc", "ababc"]),
            ("(?:(a)(b))?c", &["c", "abc", "ac", "bc"]),
            ("((a)?(b)?)c", &["c", "ac", "bc", "abc"]),
            ("(?:(a)?b){2}c", &["c", "bc", "abbc", "ababc"]),
        ];
        for (pattern, inputs) in cases {
            let mut codegen = regex(pattern, "");
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern}");
            let mut reference = regex(pattern, "");
            reference.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                for start in 0..=units.len() {
                    assert_eq!(
                        codegen.exec_from(&units, start),
                        reference.exec_from(&units, start),
                        "{pattern} input {input:?} start {start}"
                    );
                }
            }
        }

        for flags in ["g", "y"] {
            let mut codegen = regex("((a)?b)?c", flags);
            codegen.set_codegen_enabled(true);
            let mut reference = regex("((a)?b)?c", flags);
            reference.set_bytecode_enabled(true);
            let input = utf16("xabcbc");
            for last_index in 0..=input.len() + 1 {
                assert_eq!(
                    codegen.exec(&input, last_index),
                    reference.exec(&input, last_index),
                    "{flags} lastIndex {last_index}"
                );
            }
        }

        let mut codegen = regex("((a)?b)?c", "g");
        codegen.set_codegen_enabled(true);
        assert!(codegen.codegen_latin1_ready());
        let text = b"xabcbc";
        let units = utf16("xabcbc");
        for last_index in 0..=text.len() + 1 {
            assert_eq!(
                codegen.exec_latin1(text, last_index),
                codegen.exec(&units, last_index),
                "latin1 lastIndex {last_index}"
            );
        }
    }

    #[test]
    fn codegen_prefix_related_alternatives() {
        let cases: &[(&str, &[&str])] = &[
            ("aa|aab|aac", &["aa", "aab", "aac", "aad", "a", ""]),
            ("a|aa|aaa", &["a", "aa", "aaa", "aaaa", ""]),
            ("abc|ab|a", &["abc", "ab", "a", "x", ""]),
            ("a|ab|abc", &["a", "ab", "abc", "abcd", ""]),
            ("(a)|(ab)", &["a", "ab", "b", ""]),
            ("(ab)|(a)", &["ab", "a", "b", ""]),
            ("(?:a|ab)c", &["abc", "ac", "abbc", "c"]),
            ("(?:ab|a)c", &["abc", "ac", "abbc", "c"]),
            ("(?:ab|a)bc", &["abc", "ac", "abbc"]),
            ("(?:a|ab|abc)d", &["abcd", "abd", "ad", "abc"]),
            ("(?:abc|ab|a)d", &["abcd", "abd", "ad"]),
            ("(?:a|aa|aaa)b", &["ab", "aab", "aaab", "aaaab"]),
            ("(a|ab)c", &["abc", "ac", "abbc"]),
            ("(ab|a)c", &["abc", "ac", "abbc"]),
            (
                "[a-c]x|[b-d]y",
                &["ax", "bx", "cx", "dx", "ay", "by", "cy", "dy", "cz"],
            ),
            ("([a-c]x)|([b-d]y)", &["ax", "bx", "by", "cy", "dy", "cz"]),
            ("(?:a|ab)?b", &["b", "ab", "aab", "a"]),
            ("(?:ab|a){0,2}c", &["c", "ac", "abc", "abac", "aabc"]),
            ("(a|)b", &["b", "ab", "a"]),
            ("|a", &["", "a"]),
            ("a|", &["", "a"]),
        ];
        for (pattern, inputs) in cases {
            let mut codegen = regex(pattern, "");
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern}");
            let mut reference = regex(pattern, "");
            reference.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                for start in 0..=units.len() {
                    assert_eq!(
                        codegen.exec_from(&units, start),
                        reference.exec_from(&units, start),
                        "{pattern} input {input:?} start {start}"
                    );
                }
            }
        }

        for flags in ["g", "y"] {
            for pattern in ["aa|aab|aac", "(a)|(ab)"] {
                let mut codegen = regex(pattern, flags);
                codegen.set_codegen_enabled(true);
                let mut reference = regex(pattern, flags);
                reference.set_bytecode_enabled(true);
                let input = utf16("xaabaaacab");
                for last_index in 0..=input.len() + 1 {
                    assert_eq!(
                        codegen.exec(&input, last_index),
                        reference.exec(&input, last_index),
                        "{pattern} {flags} lastIndex {last_index}"
                    );
                }
            }
        }

        let mut codegen = regex("aa|aab|aac", "g");
        codegen.set_codegen_enabled(true);
        assert!(codegen.codegen_latin1_ready());
        let text = b"xaabaaacab";
        let units = utf16("xaabaaacab");
        for last_index in 0..=text.len() + 1 {
            assert_eq!(
                codegen.exec_latin1(text, last_index),
                codegen.exec(&units, last_index),
                "latin1 lastIndex {last_index}"
            );
        }
    }

    #[test]
    fn codegen_word_boundaries_and_multiline_anchors() {
        let cases: &[(&str, &str, &[&str])] = &[
            ("\\babc\\b", "", &["abc", " abc ", "xabc", ""]),
            ("\\Babc", "", &["xabc", "abc", " abc"]),
            ("^abc", "m", &["abc", "x\nabc", "xabc"]),
            ("abc$", "m", &["abc", "abc\nx", "xabc"]),
            ("^$", "m", &["", "a", "a\n\nb"]),
            ("^abc$", "m", &["abc", "x\nabc", "abc\nx"]),
            ("(\\babc\\b)", "", &["abc", " abc ", "xabc"]),
        ];
        for (pattern, flags, inputs) in cases {
            let mut codegen = regex(pattern, flags);
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern} {flags}");
            let mut reference = regex(pattern, flags);
            reference.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                for start in 0..=units.len() {
                    assert_eq!(
                        codegen.exec_from(&units, start),
                        reference.exec_from(&units, start),
                        "{pattern} {flags} input {input:?} start {start}"
                    );
                }
            }
        }

        let mut boundary = regex("\\babc\\b", "");
        boundary.set_codegen_enabled(true);
        boundary.reset_codegen_stats();
        let (matched, steps) = boundary.steps_for(&utf16("abc"), 0).unwrap();
        assert!(matched.is_some());
        assert_eq!(boundary.codegen_stats().work, 5);
        assert_eq!(steps, 6);

        let mut multiline = regex("^abc", "m");
        multiline.set_codegen_enabled(true);
        multiline.reset_codegen_stats();
        let (matched, steps) = multiline.steps_for(&utf16("abc"), 0).unwrap();
        assert!(matched.is_some());
        assert_eq!(multiline.codegen_stats().work, 4);
        assert_eq!(steps, 5);
    }

    #[test]
    fn codegen_unbounded_captures_with_sticky_and_global_offsets() {
        for flags in ["g", "y"] {
            let mut codegen = regex("(a*)b", flags);
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready());
            let mut reference = regex("(a*)b", flags);
            reference.set_bytecode_enabled(true);
            let input = utf16("aabxaaab");
            for last_index in 0..=input.len() + 1 {
                assert_eq!(
                    codegen.exec(&input, last_index),
                    reference.exec(&input, last_index),
                    "{flags} lastIndex {last_index}"
                );
            }
        }
    }

    #[test]
    fn codegen_rejects_too_many_captures() {
        let pattern = "(a)".repeat(9);
        let mut codegen = Regex::new(&pattern, "").unwrap();
        codegen.set_codegen_enabled(true);
        assert!(!codegen.codegen_ready());
        let mut reference = Regex::new(&pattern, "").unwrap();
        reference.set_bytecode_enabled(true);
        let input = utf16(&"a".repeat(9));
        assert_eq!(codegen.exec_from(&input, 0), reference.exec_from(&input, 0));
    }

    #[test]
    fn codegen_rejects_oversized_stack_plans() {
        let pattern = "(?:a|b)".repeat(65);
        let mut codegen = Regex::new(&pattern, "").unwrap();
        codegen.set_codegen_enabled(true);
        assert!(!codegen.codegen_ready());
        let mut reference = Regex::new(&pattern, "").unwrap();
        reference.set_bytecode_enabled(true);
        let input = utf16("abababab");
        assert_eq!(codegen.exec_from(&input, 0), reference.exec_from(&input, 0));
    }

    #[test]
    fn codegen_adversarial_caps() {
        // Static stack cap: too many simultaneous choices are refused.
        let pattern = "(?:a?)".repeat(65);
        let mut too_deep = Regex::new(&pattern, "").unwrap();
        too_deep.set_codegen_enabled(true);
        assert!(!too_deep.codegen_ready());

        // Runtime stack cap: the same plan fits when the limit allows it.
        let mut nested = regex("(?:a?){16}", "");
        nested.set_codegen_enabled(true);
        assert!(nested.codegen_ready());
        let summary = nested.codegen_summary().expect("summary");
        let entry_bytes = summary.entry_bytes as usize;
        assert!(summary.max_stack_entries <= 64);
        assert!(summary.max_stack_entries >= 2);
        nested.set_limits(Limits {
            max_steps: 1_000,
            max_stack_depth: 0,
        });
        assert_eq!(nested.exec_str("a", 0), Err(MatchError::StackLimit));
        assert_eq!(nested.codegen_stats().stack_exhausted, 1);
        nested.set_limits(Limits {
            max_steps: 1_000,
            max_stack_depth: 16,
        });
        assert_eq!(span(&nested.exec_str("a", 0).unwrap()), Some((0, 1)));
        assert!(nested.codegen_stats().max_stack_bytes > 0);
        assert!(
            nested.codegen_stats().max_stack_bytes
                <= (summary.max_stack_entries * entry_bytes) as u64
        );

        // Work cap: a tiny budget stops the generated scan explicitly.
        let mut work = regex("a*", "");
        work.set_codegen_enabled(true);
        work.set_limits(Limits {
            max_steps: 2,
            max_stack_depth: 64,
        });
        assert_eq!(work.exec_str("aaaa", 0), Err(MatchError::StepLimit));
        assert!(work.codegen_stats().exhausted >= 1);

        // Code-size cap: an oversized literal is refused and falls back.
        let long = "a".repeat(1_500);
        let mut large = Regex::new(&long, "").unwrap();
        large.set_codegen_enabled(true);
        assert!(!large.codegen_ready());
        let input = utf16(&long);
        assert!(large.exec_from(&input, 0).unwrap().is_some());
    }

    #[test]
    fn codegen_counters_are_shared_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Regex>();
        assert_send_sync::<CodegenStats>();

        let mut pattern = regex("a|b", "g");
        pattern.set_codegen_enabled(true);
        pattern.reset_codegen_stats();
        let input = utf16("ab");
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    for _ in 0..4 {
                        assert!(pattern.exec_from(&input, 0).unwrap().is_some());
                    }
                });
            }
        });
        let stats = pattern.codegen_stats();
        assert_eq!(stats.searches, 8);
        assert_eq!(stats.matches, 8);
        assert!(stats.work > 0);
    }

    #[test]
    fn codegen_backtracking_respects_stack_and_work() {
        let mut pattern = regex("a{0,3}ab", "");
        pattern.set_codegen_enabled(true);
        assert!(pattern.codegen_ready());
        pattern.set_limits(Limits {
            max_steps: 100,
            max_stack_depth: 0,
        });
        assert_eq!(pattern.exec_str("aaab", 0), Err(MatchError::StackLimit));
        assert_eq!(pattern.codegen_stats().stack_exhausted, 1);
        pattern.set_limits(Limits {
            max_steps: 100,
            max_stack_depth: 4,
        });
        assert_eq!(span(&pattern.exec_str("aaab", 0).unwrap()), Some((0, 4)));
        assert!(pattern.codegen_stats().max_stack_bytes > 0);

        // `ab|a` shares its `a` prefix, so the trie scans it once and still
        // performs a backward transfer to the shorter branch.
        let mut alternatives = regex("ab|a", "");
        alternatives.set_codegen_enabled(true);
        alternatives.reset_codegen_stats();
        let (_, steps) = alternatives.steps_for(&utf16("ac"), 0).unwrap();
        assert_eq!(alternatives.codegen_stats().work, 4);
        assert_eq!(steps, 5);

        let mut capture = regex("(ab|a)b", "");
        capture.set_codegen_enabled(true);
        capture.set_limits(Limits {
            max_steps: 100,
            max_stack_depth: 0,
        });
        assert_eq!(capture.exec_str("ab", 0), Err(MatchError::StackLimit));
        capture.set_limits(Limits {
            max_steps: 100,
            max_stack_depth: 4,
        });
        let matched = capture.exec_str("ab", 0).unwrap().expect("capture");
        assert_eq!(matched.captures, vec![Some((0, 2)), Some((0, 1))]);
    }

    #[test]
    fn codegen_charges_candidate_scans() {
        // Inactive prefilter: every start position is charged even when the
        // generated entry bounds check rejects it without atom work.
        let mut scan = regex("[^x]abc", "");
        scan.set_codegen_enabled(true);
        assert!(scan.codegen_ready());
        assert_eq!(scan.prefilter_kind(), PrefilterKind::None);
        scan.reset_codegen_stats();
        scan.reset_prefilter_stats();
        let (matched, steps) = scan.steps_for(&utf16("abc"), 0).unwrap();
        assert_eq!(span(&matched), None);
        assert_eq!(steps, 4);
        assert_eq!(scan.codegen_stats().work, 0);
        assert_eq!(scan.prefilter_stats().candidates, 0);
        assert_eq!(scan.prefilter_stats().skipped, 0);

        // Active literal prefilter: skipped and candidate counts stay
        // independent from the generated machine work.
        let mut literal = regex("abc", "");
        literal.set_codegen_enabled(true);
        literal.reset_codegen_stats();
        literal.reset_prefilter_stats();
        let (matched, steps) = literal.steps_for(&utf16("xxabcxx"), 0).unwrap();
        assert_eq!(span(&matched), Some((2, 5)));
        assert_eq!(steps, 6);
        assert_eq!(literal.codegen_stats().work, 3);
        assert_eq!(literal.prefilter_stats().skipped, 2);
        assert_eq!(literal.prefilter_stats().candidates, 1);

        let mut miss = regex("abc", "");
        miss.set_codegen_enabled(true);
        miss.reset_codegen_stats();
        miss.reset_prefilter_stats();
        let (matched, steps) = miss.steps_for(&utf16("xxxab"), 0).unwrap();
        assert_eq!(span(&matched), None);
        assert_eq!(steps, 4);
        assert_eq!(miss.codegen_stats().work, 0);
        assert_eq!(miss.prefilter_stats().skipped, 4);
        assert_eq!(miss.prefilter_stats().candidates, 0);
    }

    #[test]
    fn codegen_charges_assertion_backtracks() {
        // Overlapping assertion alternatives charge each failed branch
        // before retrying, so the exact budget is the success boundary.
        let mut assertion = regex("(?=ab|ac)ac", "");
        assertion.set_codegen_enabled(true);
        let (matched, steps) = assertion.steps_for(&utf16("ac"), 0).unwrap();
        assert!(matched.is_some());
        assert_eq!(assertion.codegen_stats().work, 9);
        assert_eq!(steps, 10);
        assertion.set_limits(Limits {
            max_steps: steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(assertion.exec_str("ac", 0), Err(MatchError::StepLimit));
        assertion.set_limits(Limits {
            max_steps: steps,
            max_stack_depth: 64,
        });
        assert!(assertion.exec_str("ac", 0).unwrap().is_some());

        // A variable-width lookahead charges the failed longer branch
        // before restoring and trying the shorter one.
        let mut variable = regex("(?=ab|a)a", "");
        variable.set_codegen_enabled(true);
        let (matched, steps) = variable.steps_for(&utf16("ac"), 0).unwrap();
        assert!(matched.is_some());
        let work = variable.codegen_stats().work;
        let stack = variable.codegen_stats().max_stack_bytes;
        assert!(work > 0);
        variable.set_limits(Limits {
            max_steps: steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(variable.exec_str("ac", 0), Err(MatchError::StepLimit));
        variable.set_limits(Limits {
            max_steps: steps,
            max_stack_depth: 64,
        });
        assert!(variable.exec_str("ac", 0).unwrap().is_some());
        println!("codegen variable assertion: steps={steps} work={work} stack={stack}");
    }

    #[test]
    fn codegen_preserves_latin1_fold_boundary() {
        // Non-ASCII ignore-case declines to the reference matcher. The legacy
        // folds from Latin-1 to non-Latin-1 stay in the reference, including
        // micro sign to Greek mu and y-diaeresis to Y-diaeresis.
        for (pattern, input) in [("µ", "μ"), ("μ", "µ"), ("ÿ", "Ÿ"), ("Ÿ", "ÿ")] {
            let mut codegen = regex(pattern, "i");
            codegen.set_codegen_enabled(true);
            assert!(!codegen.codegen_ready(), "{pattern}");
            let reference = regex(pattern, "i");
            let units = utf16(input);
            assert_eq!(
                codegen.exec_from(&units, 0),
                reference.exec_from(&units, 0),
                "{pattern} {input}"
            );
            assert!(
                reference
                    .exec_from_without_prefilter(&units, 0)
                    .unwrap()
                    .is_some(),
                "{pattern} {input} fold"
            );
        }

        // ASCII ignore-case still uses the generated path.
        let mut ascii = regex("m", "i");
        ascii.set_codegen_enabled(true);
        assert!(ascii.codegen_ready());
        assert_eq!(
            span(&ascii.exec_from(&utf16("M"), 0).unwrap()),
            Some((0, 1))
        );
    }

    #[test]
    fn codegen_latin1_matches_utf16() {
        for (pattern, flags) in [
            ("abc", "g"),
            ("[a-c]{2}", "g"),
            ("a{0,3}", "g"),
            ("(a|b)c", "g"),
            ("(a){2,3}", "g"),
            ("a*", "g"),
            ("a+b", "g"),
            ("(a*)b", "g"),
            ("\\babc\\b", "g"),
            ("abc", "ig"),
            ("[a-c]+", "ig"),
            ("(a)b", "ig"),
            ("(a)\\1", "g"),
            ("(.)\\1", "g"),
            ("(?=a)a", "g"),
            ("(?<=a)b", "g"),
            ("(?!a)b", "g"),
            ("(?<!a)b", "g"),
            ("(?=(a))a", "g"),
            ("(?=a|b)[ab]", "g"),
            ("(?<=a|b)c", "g"),
            ("(?=(a)|(b))[ab]", "g"),
            ("(?:a|b)c", "g"),
            ("(?:a|b|c)", "ig"),
            ("cat|car|can", "g"),
            ("a|ab", "g"),
            ("ab|a", "g"),
            ("(?:[a-c]|x)y", "g"),
            ("^abc", "gm"),
            ("abc$", "gm"),
            ("^abc$", "g"),
            ("", "g"),
        ] {
            let mut codegen = regex(pattern, flags);
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_latin1_ready(), "{pattern}");
            let text = b"xxabcxxab";
            let units = utf16("xxabcxxab");
            for last_index in 0..=text.len() + 1 {
                assert_eq!(
                    codegen.exec_latin1(text, last_index),
                    codegen.exec(&units, last_index),
                    "{pattern} lastIndex {last_index}"
                );
            }
        }
    }

    #[test]
    fn codegen_handles_lone_surrogates() {
        let input = [0xD800u16, 0x0061, 0x0062];
        let pattern = Regex::new_utf16(&[0x0061, 0x0062], Flags::default()).unwrap();
        let mut codegen = pattern.clone();
        codegen.set_codegen_enabled(true);
        assert!(codegen.codegen_ready());
        let mut bytecode = pattern.clone();
        bytecode.set_bytecode_enabled(true);
        for start in 0..=input.len() {
            assert_eq!(
                codegen.exec_from(&input, start),
                bytecode.exec_from(&input, start),
                "start {start}"
            );
        }

        let pattern = Regex::new_utf16(&[0xD800], Flags::default()).unwrap();
        let mut codegen = pattern.clone();
        codegen.set_codegen_enabled(true);
        assert!(codegen.codegen_ready());
        let matched = codegen.exec_from(&input, 0).unwrap().expect("surrogate");
        assert_eq!((matched.start, matched.end), (0, 1));
    }

    #[test]
    fn codegen_counters_and_precedence() {
        let mut pattern = regex("abc", "g");
        pattern.set_codegen_enabled(true);
        pattern.reset_codegen_stats();
        pattern.reset_prefilter_stats();
        pattern.exec_from(&utf16("xxabc"), 0).unwrap();
        let stats = pattern.codegen_stats();
        assert_eq!(stats.searches, 1);
        assert_eq!(stats.matches, 1);
        assert!(stats.work > 0);
        let prefilter = pattern.prefilter_stats();
        assert_eq!(prefilter.candidates, 1);
        assert_eq!(prefilter.skipped, 2);

        let mut both = regex("abc", "");
        both.set_jit_enabled(true);
        both.set_codegen_enabled(true);
        assert!(both.jit_ready());
        assert!(both.codegen_ready());
        both.exec_from(&utf16("abc"), 0).unwrap();
        assert_eq!(both.last_execution(), JitExecution::CodegenArm64);
    }

    #[test]
    fn codegen_measurements() {
        use std::time::Instant;

        let text = format!("{}b", "a".repeat(2000));
        let units = utf16(&text);
        let mut codegen = regex("aaaaaaaab", "");
        codegen.set_codegen_enabled(true);
        assert!(codegen.codegen_ready());
        let mut bytecode = regex("aaaaaaaab", "");
        bytecode.set_bytecode_enabled(true);
        assert!(bytecode.bytecode_ready());

        let (matched_codegen, steps_codegen) =
            codegen.steps_for(&units, 0).expect("codegen search");
        let (matched_bytecode, steps_bytecode) =
            bytecode.steps_for(&units, 0).expect("bytecode search");
        assert_eq!(span(&matched_codegen), span(&matched_bytecode));

        let iterations = 20;
        let start = Instant::now();
        for _ in 0..iterations {
            let _ = codegen.find(&units).expect("codegen repeat");
        }
        let codegen_time = start.elapsed();
        let start = Instant::now();
        for _ in 0..iterations {
            let _ = bytecode.find(&units).expect("bytecode repeat");
        }
        let bytecode_time = start.elapsed();
        println!(
            "codegen measurement: pattern=aaaaaaaab steps codegen={steps_codegen} bytecode={steps_bytecode} time codegen={codegen_time:?} bytecode={bytecode_time:?}"
        );

        let input = utf16("aaab");
        let mut backtracking = regex("(a{0,3})ab", "");
        backtracking.set_codegen_enabled(true);
        assert!(backtracking.codegen_ready());
        let (matched, steps) = backtracking
            .steps_for(&input, 0)
            .expect("backtracking search");
        assert_eq!(span(&matched), Some((0, 4)));
        assert_eq!(
            matched.expect("match").captures,
            vec![Some((0, 4)), Some((0, 2))]
        );
        let stats = backtracking.codegen_stats();
        assert_eq!(steps, 13);
        assert_eq!(stats.work, 12);
        assert_eq!(stats.max_stack_bytes, 96);
        assert_eq!(
            backtracking
                .codegen_summary()
                .expect("summary")
                .max_stack_entries,
            3
        );
        println!(
            "codegen backtracking measurement: steps={steps} work={} stack={} candidates={}",
            stats.work,
            stats.max_stack_bytes,
            backtracking.prefilter_stats().candidates
        );

        let mut star = regex("a*", "");
        star.set_codegen_enabled(true);
        let (matched, steps) = star.steps_for(&utf16("aaa"), 0).expect("star search");
        assert_eq!(span(&matched), Some((0, 3)));
        assert_eq!(steps, 6);
        assert_eq!(star.codegen_stats().work, 5);
        assert_eq!(star.codegen_stats().max_stack_bytes, 24);

        let mut star_suffix = regex("a*b", "");
        star_suffix.set_codegen_enabled(true);
        star_suffix.reset_codegen_stats();
        star_suffix.reset_prefilter_stats();
        let (matched, steps) = star_suffix
            .steps_for(&utf16("xxxab"), 0)
            .expect("star suffix search");
        assert_eq!(span(&matched), Some((3, 5)));
        assert_eq!(steps, 8);
        assert_eq!(star_suffix.codegen_stats().work, 4);
        let prefilter = star_suffix.prefilter_stats();
        assert_eq!(prefilter.skipped, 3);
        assert_eq!(prefilter.candidates, 1);
        println!(
            "codegen unbounded measurement: steps={steps} work={} skipped={} candidates={}",
            star_suffix.codegen_stats().work,
            prefilter.skipped,
            prefilter.candidates
        );
    }

    #[test]
    fn codegen_dispatch_negative_cases() {
        let cases: &[(&str, &str, &[&str])] = &[
            ("(?:a|b)c", "i", &["AC", "Bc", "aC", "cc", ""]),
            ("(?:^a|^b)c", "m", &["ac", "b\nbc", "xac"]),
            ("(?:a|b).", "s", &["a\n", "b\r", "c\n"]),
            ("(?:a|b)$", "m", &["a\nb", "ab", "b"]),
            ("(?:a|b)?", "", &["", "a", "b", "c"]),
            ("(?:a|b)?c", "", &["", "c", "ac", "bc", "cc"]),
            ("(?:(?:a|b)|(?:c|d))e", "", &["ae", "be", "ce", "de", "ee"]),
        ];
        for (pattern, flags, inputs) in cases {
            let mut codegen = regex(pattern, flags);
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern} {flags}");
            let mut reference = regex(pattern, flags);
            reference.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                for start in 0..=units.len() {
                    assert_eq!(
                        codegen.exec_from(&units, start),
                        reference.exec_from(&units, start),
                        "{pattern} {flags} input {input:?} start {start}"
                    );
                }
            }
        }

        // A surrogate pair is two units, so dispatch must not skip it.
        let input = [0x0061u16, 0xD83D, 0xDE00, 0x0062];
        let mut codegen = regex("(?:a|b).", "");
        codegen.set_codegen_enabled(true);
        let mut reference = regex("(?:a|b).", "");
        reference.set_bytecode_enabled(true);
        for start in 0..=input.len() {
            assert_eq!(
                codegen.exec_from(&input, start),
                reference.exec_from(&input, start),
                "surrogate start {start}"
            );
        }
    }

    #[test]
    fn codegen_dispatch_cache_reuse() {
        let mut pattern = regex("(?:a|b|c)d", "g");
        pattern.set_codegen_enabled(true);
        pattern.reset_codegen_stats();
        let units = utf16("ad bd cd dd");
        for _ in 0..3 {
            assert_eq!(span(&pattern.exec_from(&units, 0).unwrap()), Some((0, 2)));
            assert_eq!(span(&pattern.exec_from(&units, 3).unwrap()), Some((3, 5)));
            assert_eq!(span(&pattern.exec_from(&units, 6).unwrap()), Some((6, 8)));
            assert_eq!(pattern.exec_from(&units, 9).unwrap(), None);
        }
        let stats = pattern.codegen_stats();
        assert_eq!(stats.searches, 12);
        assert_eq!(stats.matches, 9);
        assert!(stats.work > 0);
        assert_eq!(stats.fallbacks, 0);
    }

    #[test]
    fn codegen_literal_trie_measurements() {
        let inputs = ["cat", "car", "can", "cab", "ca", "dog"];
        let mut codegen = regex("cat|car|can", "");
        codegen.set_codegen_enabled(true);
        assert!(codegen.codegen_ready());
        assert_eq!(codegen.codegen_summary().expect("summary").choices, 0);
        let mut reference = regex("cat|car|can", "");
        reference.set_bytecode_enabled(true);
        let mut codegen_total = 0;
        let mut bytecode_total = 0;
        for input in inputs {
            let units = utf16(input);
            let (codegen_match, codegen_steps) = codegen.steps_for(&units, 0).expect("codegen");
            let (bytecode_match, bytecode_steps) =
                reference.steps_for(&units, 0).expect("bytecode");
            assert_eq!(span(&codegen_match), span(&bytecode_match));
            codegen_total += codegen_steps;
            bytecode_total += bytecode_steps;
        }
        println!("codegen literal trie: steps codegen={codegen_total} bytecode={bytecode_total}");
        assert!(codegen_total < bytecode_total);
    }

    #[test]
    fn codegen_intersect_measurements() {
        let inputs = ["ax", "bx", "cx", "dx", "ay", "by", "cy", "dy", "cz"];
        let mut codegen = regex("[a-c]x|[b-d]y", "");
        codegen.set_codegen_enabled(true);
        assert!(codegen.codegen_ready());
        let mut reference = regex("[a-c]x|[b-d]y", "");
        reference.set_bytecode_enabled(true);
        let mut codegen_total = 0;
        let mut bytecode_total = 0;
        for input in inputs {
            let units = utf16(input);
            let (codegen_match, codegen_steps) = codegen.steps_for(&units, 0).expect("codegen");
            let (bytecode_match, bytecode_steps) =
                reference.steps_for(&units, 0).expect("bytecode");
            assert_eq!(span(&codegen_match), span(&bytecode_match));
            assert_eq!(
                codegen_match.map(|matched| matched.captures),
                bytecode_match.map(|matched| matched.captures),
                "{input}"
            );
            codegen_total += codegen_steps;
            bytecode_total += bytecode_steps;
        }
        println!(
            "codegen intersect matrix: steps codegen={codegen_total} bytecode={bytecode_total}"
        );
        assert!(codegen_total < bytecode_total);

        let mut exclusive = regex("[a-c]x|[b-d]y", "");
        exclusive.set_codegen_enabled(true);
        exclusive.reset_codegen_stats();
        let (matched, exclusive_steps) = exclusive.steps_for(&utf16("ax"), 0).unwrap();
        assert_eq!(span(&matched), Some((0, 2)));
        assert_eq!(exclusive.codegen_stats().max_stack_bytes, 0);

        let mut shared = regex("[a-c]x|[b-d]y", "");
        shared.set_codegen_enabled(true);
        shared.reset_codegen_stats();
        let (matched, shared_steps) = shared.steps_for(&utf16("by"), 0).unwrap();
        assert_eq!(span(&matched), Some((0, 2)));
        assert!(shared.codegen_stats().max_stack_bytes > 0);
        println!("codegen intersect exclusive={exclusive_steps} shared={shared_steps}");

        let mut budget = regex("[a-c]x|[b-d]y", "");
        budget.set_codegen_enabled(true);
        let (matched, steps) = budget.steps_for(&utf16("by"), 0).unwrap();
        assert_eq!(span(&matched), Some((0, 2)));
        budget.set_limits(Limits {
            max_steps: steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(budget.exec_str("by", 0), Err(MatchError::StepLimit));
        budget.set_limits(Limits {
            max_steps: steps,
            max_stack_depth: 0,
        });
        assert_eq!(budget.exec_str("by", 0), Err(MatchError::StackLimit));
        budget.set_limits(Limits {
            max_steps: steps,
            max_stack_depth: 4,
        });
        assert!(budget.exec_str("by", 0).unwrap().is_some());
    }

    #[test]
    fn codegen_prefix_alt_measurements() {
        let matrix: &[(&str, &[&str])] = &[
            ("(?:a|ab)c", &["abc", "ac", "abbc"]),
            ("(?:ab|a)c", &["abc", "ac", "abbc"]),
            ("(?:a|aa|aaa)b", &["ab", "aab", "aaab", "aaaab"]),
            ("(?:foo|bar|baz)", &["foo", "bar", "baz", "qux"]),
        ];
        let mut codegen_total = 0;
        let mut bytecode_total = 0;
        for (pattern, inputs) in matrix {
            let mut codegen = regex(pattern, "");
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern}");
            let mut reference = regex(pattern, "");
            reference.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                let (codegen_match, codegen_steps) = codegen.steps_for(&units, 0).expect("codegen");
                let (bytecode_match, bytecode_steps) =
                    reference.steps_for(&units, 0).expect("bytecode");
                assert_eq!(span(&codegen_match), span(&bytecode_match));
                assert_eq!(
                    codegen_match.map(|matched| matched.captures),
                    bytecode_match.map(|matched| matched.captures),
                    "{pattern} {input}"
                );
                codegen_total += codegen_steps;
                bytecode_total += bytecode_steps;
            }
        }
        println!("codegen prefix matrix: steps codegen={codegen_total} bytecode={bytecode_total}");
        assert!(
            codegen_total < bytecode_total,
            "codegen {codegen_total} bytecode {bytecode_total}"
        );

        let mut backtrack = regex("(?:a|ab)c", "");
        backtrack.set_codegen_enabled(true);
        backtrack.reset_codegen_stats();
        let (matched, steps) = backtrack.steps_for(&utf16("abc"), 0).unwrap();
        assert_eq!(span(&matched), Some((0, 3)));
        let stats = backtrack.codegen_stats();
        assert!(stats.work > 0);
        assert!(stats.max_stack_bytes > 0);
        println!(
            "codegen prefix backtrack: steps={steps} work={} stack={}",
            stats.work, stats.max_stack_bytes
        );

        let mut exhausted = regex("(?:a|aa|aaa)b", "");
        exhausted.set_codegen_enabled(true);
        exhausted.reset_codegen_stats();
        exhausted.set_limits(Limits {
            max_steps: 3,
            max_stack_depth: 64,
        });
        assert_eq!(exhausted.exec_str("aaab", 0), Err(MatchError::StepLimit));
        assert!(exhausted.codegen_stats().exhausted >= 1);
    }

    #[test]
    fn codegen_prefix_alt_budget() {
        let mut pattern = regex("(?:a|ab)c", "");
        pattern.set_codegen_enabled(true);
        assert!(pattern.codegen_ready());
        let (matched, steps) = pattern.steps_for(&utf16("abc"), 0).unwrap();
        assert_eq!(span(&matched), Some((0, 3)));

        pattern.set_limits(Limits {
            max_steps: steps - 1,
            max_stack_depth: 64,
        });
        assert_eq!(pattern.exec_str("abc", 0), Err(MatchError::StepLimit));

        pattern.set_limits(Limits {
            max_steps: steps,
            max_stack_depth: 0,
        });
        assert_eq!(pattern.exec_str("abc", 0), Err(MatchError::StackLimit));

        pattern.set_limits(Limits {
            max_steps: steps,
            max_stack_depth: 4,
        });
        assert_eq!(span(&pattern.exec_str("abc", 0).unwrap()), Some((0, 3)));
    }

    #[test]
    fn codegen_dispatch_measurements() {
        let matrix: &[(&str, &[&str])] = &[
            ("(?:a|b|c)d", &["ad", "bd", "cd", "dd"]),
            ("(?:[a-c]|x|y)z", &["az", "bz", "cz", "xz", "yz", "wz"]),
            ("(?:foo|bar|baz)", &["foo", "bar", "baz", "qux"]),
            ("(?:cat|dog)(?:s)?", &["cat", "cats", "dog", "dogs", "dodo"]),
        ];
        let mut codegen_total = 0;
        let mut bytecode_total = 0;
        for (pattern, inputs) in matrix {
            let mut codegen = regex(pattern, "");
            codegen.set_codegen_enabled(true);
            assert!(codegen.codegen_ready(), "{pattern}");
            let mut reference = regex(pattern, "");
            reference.set_bytecode_enabled(true);
            for input in *inputs {
                let units = utf16(input);
                let (codegen_match, codegen_steps) =
                    codegen.steps_for(&units, 0).expect("codegen search");
                let (bytecode_match, bytecode_steps) =
                    reference.steps_for(&units, 0).expect("bytecode search");
                assert_eq!(span(&codegen_match), span(&bytecode_match));
                assert_eq!(
                    codegen_match.map(|matched| matched.captures),
                    bytecode_match.map(|matched| matched.captures),
                    "{pattern} {input}"
                );
                codegen_total += codegen_steps;
                bytecode_total += bytecode_steps;
            }
        }
        println!(
            "codegen dispatch matrix: steps codegen={codegen_total} bytecode={bytecode_total}"
        );
        assert!(
            codegen_total < bytecode_total,
            "codegen {codegen_total} bytecode {bytecode_total}"
        );
    }

    #[test]
    fn prefilter_randomized_equivalence() {
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 = self
                    .0
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                self.0 >> 33
            }
            fn below(&mut self, limit: usize) -> usize {
                (self.next() as usize) % limit
            }
        }

        fn primitive(rng: &mut Rng) -> &'static str {
            const ATOMS: &[&str] = &["a", "b", "c", "é", "😀", "\\d", "[ab]", "."];
            ATOMS[rng.below(ATOMS.len())]
        }

        fn expression(rng: &mut Rng, depth: usize) -> String {
            if depth == 0 {
                return primitive(rng).to_owned();
            }
            let inner = |rng: &mut Rng| expression(rng, depth - 1);
            match rng.below(12) {
                0 => format!("{}|{}", inner(rng), inner(rng)),
                1 => format!("{}|", inner(rng)),
                2 => format!("(?:{}){}", inner(rng), ["?", "*", "+"][rng.below(3)]),
                3 => format!("({}){}", inner(rng), ["?", "*", "+", "{2}"][rng.below(4)]),
                4 => format!("^{}", inner(rng)),
                5 => format!("{}$", inner(rng)),
                6 => format!("(?={}){}", inner(rng), primitive(rng)),
                7 => format!("(?<=a){}", inner(rng)),
                8 => format!("\\b{}", inner(rng)),
                9 => format!("{}{}", inner(rng), inner(rng)),
                10 => format!("({}){}", primitive(rng), "\\1"),
                _ => primitive(rng).to_owned(),
            }
        }

        const FLAGS: &[&str] = &["", "m", "i", "u", "mu", "iu", "y", "g"];
        const CHARS: &[&str] = &["a", "b", "c", "é", "😀", "\n"];
        let mut rng = Rng(0x5eed_cafe_f00d);
        for _ in 0..1_200 {
            let pattern = expression(&mut rng, 2);
            let flags = FLAGS[rng.below(FLAGS.len())];
            let Ok(compiled) = Regex::new(&pattern, flags) else {
                continue;
            };
            let mut input = String::new();
            for _ in 0..rng.below(7) {
                input.push_str(CHARS[rng.below(CHARS.len())]);
            }
            let units = utf16(&input);
            for start in 0..=units.len() {
                let fast = compiled.exec_from(&units, start);
                let slow = compiled.exec_from_without_prefilter(&units, start);
                assert_eq!(
                    fast, slow,
                    "pattern {pattern:?} flags {flags:?} input {input:?} start {start}"
                );
            }
        }
    }

    #[test]
    fn prefilter_respects_last_index_and_sticky() {
        let global = regex("a", "g");
        assert_eq!(span(&global.exec(&utf16("ba"), 1).unwrap()), Some((1, 2)));

        let anchored = regex("^a", "g");
        assert_eq!(anchored.exec(&utf16("ba"), 1).unwrap(), None);

        let multiline = regex("^a", "gm");
        assert_eq!(
            span(&multiline.exec(&utf16("x\na"), 2).unwrap()),
            Some((2, 3))
        );

        let sticky_anchor = regex("^a", "y");
        assert_eq!(sticky_anchor.exec(&utf16("ba"), 1).unwrap(), None);

        let sticky = regex("a", "y");
        assert_eq!(span(&sticky.exec(&utf16("ba"), 1).unwrap()), Some((1, 2)));
        assert_eq!(sticky.exec(&utf16("ba"), 0).unwrap(), None);
    }

    #[test]
    fn unsupported_features_are_rejected() {
        assert!(Regex::new("a", "u").is_ok());
        assert!(Regex::new("a", "v").is_ok());
        assert!(Regex::new("a", "uv").is_err());
        assert!(Regex::new("\\k<name>", "").is_ok());
    }

    #[test]
    fn syntax_errors_are_rejected() {
        assert_eq!(
            Regex::new("*a", "").unwrap_err(),
            CompileError::QuantifierWithoutAtom
        );
        assert_eq!(
            Regex::new("a{3,2}", "").unwrap_err(),
            CompileError::QuantifierOutOfOrder
        );
        assert_eq!(
            Regex::new("(", "").unwrap_err(),
            CompileError::MissingParentheses
        );
        assert_eq!(
            Regex::new("a)", "").unwrap_err(),
            CompileError::ParenthesesUnmatched
        );
        assert_eq!(
            Regex::new("[a", "").unwrap_err(),
            CompileError::CharacterClassUnmatched
        );
        assert_eq!(
            Regex::new("[z-a]", "").unwrap_err(),
            CompileError::CharacterClassRangeOutOfOrder
        );
        assert_eq!(
            Regex::new("\\", "").unwrap_err(),
            CompileError::EscapeUnterminated
        );
        assert_eq!(
            Regex::new("a", "q").unwrap_err(),
            CompileError::InvalidRegularExpressionFlags
        );
    }

    #[test]
    fn invalid_quantifier_braces_are_literals() {
        assert_eq!(span(&exec("a{", "", "a{")), Some((0, 2)));
        assert_eq!(span(&exec("a{2", "", "a{2")), Some((0, 3)));
        assert_eq!(span(&exec("a{,2}", "", "a{,2}")), Some((0, 5)));
        assert_eq!(span(&exec("a{0}", "", "aaa")), Some((0, 0)));
    }

    #[test]
    fn dollar_without_multiline_is_end_of_input() {
        assert_eq!(span(&exec("a$", "", "a\n")), None);
        assert_eq!(span(&exec("a$", "m", "a\n")), Some((0, 1)));
    }

    // Run with a native JavaScriptCore shell:
    //   NATIVE_JSC=/path/to/jsc cargo test -- --ignored yarr_native
    //
    // The test never falls back to a different engine and never skips silently:
    // a missing NATIVE_JSC is a failure.
    struct Case {
        pattern: &'static str,
        flags: &'static str,
        input: &'static str,
        start: usize,
    }

    impl NativeCase for Case {
        fn pattern(&self) -> &str {
            self.pattern
        }

        fn flags(&self) -> &str {
            self.flags
        }

        fn input(&self) -> &str {
            self.input
        }

        fn start(&self) -> usize {
            self.start
        }
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn yarr_native_differential() {
        let cases = [
            Case {
                pattern: "",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "",
                flags: "",
                input: "abc",
                start: 0,
            },
            Case {
                pattern: "abc",
                flags: "",
                input: "xxabcxx",
                start: 0,
            },
            Case {
                pattern: "abc",
                flags: "g",
                input: "xxabcxx",
                start: 3,
            },
            Case {
                pattern: "a",
                flags: "y",
                input: "ba",
                start: 0,
            },
            Case {
                pattern: "a",
                flags: "y",
                input: "ba",
                start: 1,
            },
            Case {
                pattern: ".",
                flags: "",
                input: "\n",
                start: 0,
            },
            Case {
                pattern: ".",
                flags: "s",
                input: "\n",
                start: 0,
            },
            Case {
                pattern: "a.c",
                flags: "",
                input: "a\nc",
                start: 0,
            },
            Case {
                pattern: "a.c",
                flags: "s",
                input: "a\nc",
                start: 0,
            },
            Case {
                pattern: "a*",
                flags: "",
                input: "aaaa",
                start: 0,
            },
            Case {
                pattern: "a*?",
                flags: "",
                input: "aaaa",
                start: 0,
            },
            Case {
                pattern: "a+",
                flags: "",
                input: "baaa",
                start: 0,
            },
            Case {
                pattern: "a+?",
                flags: "",
                input: "baaa",
                start: 0,
            },
            Case {
                pattern: "a?",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "a??",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "a{2,4}",
                flags: "",
                input: "aaaaa",
                start: 0,
            },
            Case {
                pattern: "a{2,4}?",
                flags: "",
                input: "aaaaa",
                start: 0,
            },
            Case {
                pattern: "a{2,}",
                flags: "",
                input: "aaaaa",
                start: 0,
            },
            Case {
                pattern: "a{0}",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "a{",
                flags: "",
                input: "a{",
                start: 0,
            },
            Case {
                pattern: "a{2",
                flags: "",
                input: "a{2",
                start: 0,
            },
            Case {
                pattern: "a{,2}",
                flags: "",
                input: "a{,2}",
                start: 0,
            },
            Case {
                pattern: "(a)",
                flags: "",
                input: "ba",
                start: 0,
            },
            Case {
                pattern: "(a)?(b)",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "(a)(b)?",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "(a|b)+",
                flags: "",
                input: "abba",
                start: 0,
            },
            Case {
                pattern: "(a|(b))+",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(?:(a)|b)*",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "((a)|(b))*",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(a?)*",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "(a*)*b",
                flags: "",
                input: "aaab",
                start: 0,
            },
            Case {
                pattern: "(a+)+b",
                flags: "",
                input: "aaab",
                start: 0,
            },
            Case {
                pattern: "(a+)+b",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "(?:ab)+",
                flags: "",
                input: "abab",
                start: 0,
            },
            Case {
                pattern: "a|b",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "a|",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "|a",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "(a|b)|c",
                flags: "",
                input: "c",
                start: 0,
            },
            Case {
                pattern: "^abc$",
                flags: "",
                input: "abc",
                start: 0,
            },
            Case {
                pattern: "^abc$",
                flags: "",
                input: "xabc",
                start: 0,
            },
            Case {
                pattern: "^b",
                flags: "m",
                input: "a\nb",
                start: 0,
            },
            Case {
                pattern: "a$",
                flags: "m",
                input: "a\nb",
                start: 0,
            },
            Case {
                pattern: "a$",
                flags: "",
                input: "a\n",
                start: 0,
            },
            Case {
                pattern: "^$",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "^$",
                flags: "m",
                input: "\n",
                start: 0,
            },
            Case {
                pattern: "\\bword\\b",
                flags: "",
                input: "a word!",
                start: 0,
            },
            Case {
                pattern: "\\Bord",
                flags: "",
                input: "word",
                start: 0,
            },
            Case {
                pattern: "[a-c]+",
                flags: "",
                input: "xxabcx",
                start: 0,
            },
            Case {
                pattern: "[^a-c]+",
                flags: "",
                input: "abxyc",
                start: 0,
            },
            Case {
                pattern: "[\\d\\s]+",
                flags: "",
                input: "a 12 b",
                start: 0,
            },
            Case {
                pattern: "[a\\-z]+",
                flags: "",
                input: "-az",
                start: 0,
            },
            Case {
                pattern: "[]",
                flags: "",
                input: "anything",
                start: 0,
            },
            Case {
                pattern: "[^]",
                flags: "",
                input: "x",
                start: 0,
            },
            Case {
                pattern: "[\\w-]+",
                flags: "",
                input: "--a_1--",
                start: 0,
            },
            Case {
                pattern: "[\\d-a]",
                flags: "",
                input: "-a5",
                start: 0,
            },
            Case {
                pattern: "[a-]",
                flags: "",
                input: "-a",
                start: 0,
            },
            Case {
                pattern: "[-a]",
                flags: "",
                input: "-a",
                start: 0,
            },
            Case {
                pattern: "\\d{2,3}",
                flags: "",
                input: "a123",
                start: 0,
            },
            Case {
                pattern: "\\x41\\u0042\\cC",
                flags: "",
                input: "ABC",
                start: 0,
            },
            Case {
                pattern: "\\0",
                flags: "",
                input: "\0",
                start: 0,
            },
            Case {
                pattern: "\\101",
                flags: "",
                input: "A",
                start: 0,
            },
            Case {
                pattern: "\\8",
                flags: "",
                input: "8",
                start: 0,
            },
            Case {
                pattern: "\\12",
                flags: "",
                input: "\n",
                start: 0,
            },
            Case {
                pattern: "(a)\\12",
                flags: "",
                input: "a\n",
                start: 0,
            },
            Case {
                pattern: "\\u{41}",
                flags: "",
                input: "u{41}",
                start: 0,
            },
            Case {
                pattern: "\\q",
                flags: "",
                input: "q",
                start: 0,
            },
            Case {
                pattern: "\\p",
                flags: "",
                input: "p",
                start: 0,
            },
            Case {
                pattern: "\\c1",
                flags: "",
                input: "\\c1",
                start: 0,
            },
            Case {
                pattern: "[\\c1]",
                flags: "",
                input: "\\c1",
                start: 0,
            },
            Case {
                pattern: "(ab)\\1",
                flags: "",
                input: "abab",
                start: 0,
            },
            Case {
                pattern: "(a)?b\\1",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "(a*)\\1",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(a)\\1",
                flags: "i",
                input: "aA",
                start: 0,
            },
            Case {
                pattern: "\\1(a)",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(a)\\1+",
                flags: "",
                input: "aaaa",
                start: 0,
            },
            Case {
                pattern: "abc",
                flags: "i",
                input: "xABC",
                start: 0,
            },
            Case {
                pattern: "é",
                flags: "i",
                input: "É",
                start: 0,
            },
            Case {
                pattern: "Σ",
                flags: "i",
                input: "σ",
                start: 0,
            },
            Case {
                pattern: "Σ",
                flags: "i",
                input: "ς",
                start: 0,
            },
            Case {
                pattern: "k",
                flags: "i",
                input: "\u{212a}",
                start: 0,
            },
            Case {
                pattern: "[\u{3a3}]",
                flags: "i",
                input: "ς",
                start: 0,
            },
            Case {
                pattern: "[\u{3a3}]",
                flags: "i",
                input: "σ",
                start: 0,
            },
            Case {
                pattern: ".",
                flags: "",
                input: "😀",
                start: 0,
            },
            Case {
                pattern: "..",
                flags: "",
                input: "😀",
                start: 0,
            },
            Case {
                pattern: "😀",
                flags: "",
                input: "x😀y",
                start: 0,
            },
            Case {
                pattern: "\\u2028",
                flags: "",
                input: "\u{2028}",
                start: 0,
            },
            Case {
                pattern: "^.$",
                flags: "m",
                input: "\u{2029}",
                start: 0,
            },
            Case {
                pattern: "\\s+",
                flags: "",
                input: "\u{feff}\u{a0}",
                start: 0,
            },
            Case {
                pattern: "^.*$",
                flags: "",
                input: "abc\ndef",
                start: 0,
            },
            Case {
                pattern: "^.*$",
                flags: "m",
                input: "abc\ndef",
                start: 0,
            },
            Case {
                pattern: ".*",
                flags: "",
                input: "abc\ndef",
                start: 0,
            },
            Case {
                pattern: ".*$",
                flags: "",
                input: "abc\ndef",
                start: 0,
            },
            Case {
                pattern: "a.*?b",
                flags: "",
                input: "axbxb",
                start: 0,
            },
            Case {
                pattern: "(a|b)*?c",
                flags: "",
                input: "ababc",
                start: 0,
            },
            Case {
                pattern: "(?:a|ab)+",
                flags: "",
                input: "abab",
                start: 0,
            },
            Case {
                pattern: "(ab|a)+",
                flags: "",
                input: "aba",
                start: 0,
            },
            Case {
                pattern: "^(a|b)+$",
                flags: "",
                input: "abba",
                start: 0,
            },
            Case {
                pattern: "^(a+)+$",
                flags: "",
                input: "aaaa",
                start: 0,
            },
            Case {
                pattern: "\\b",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "\\B",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "]",
                flags: "",
                input: "]",
                start: 0,
            },
            Case {
                pattern: "}",
                flags: "",
                input: "}",
                start: 0,
            },
            Case {
                pattern: "\\?",
                flags: "",
                input: "?",
                start: 0,
            },
            Case {
                pattern: "\\/",
                flags: "",
                input: "/",
                start: 0,
            },
            Case {
                pattern: "((a)|b)*",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "((a)|b)*",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "((a)|b)*",
                flags: "",
                input: "ba",
                start: 0,
            },
            Case {
                pattern: "(a|(b))*",
                flags: "",
                input: "ba",
                start: 0,
            },
            Case {
                pattern: "(a?)*",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "(a?)*",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "(a*)*",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "(a*)*",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "(a*)+b",
                flags: "",
                input: "aaab",
                start: 0,
            },
            Case {
                pattern: "(a|)*",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(a|)+",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(a|b){2,3}",
                flags: "",
                input: "aba",
                start: 0,
            },
            Case {
                pattern: "(a|b){2,3}?",
                flags: "",
                input: "aba",
                start: 0,
            },
            Case {
                pattern: "(a)?(b)?",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "(a)?",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "(a)?",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "(a|b)?",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "(a|ab)c",
                flags: "",
                input: "abc",
                start: 0,
            },
            Case {
                pattern: "(ab|a)c",
                flags: "",
                input: "abc",
                start: 0,
            },
            Case {
                pattern: "(a*)(b*)",
                flags: "",
                input: "aaabbb",
                start: 0,
            },
            Case {
                pattern: "(a)(b)\\2\\1",
                flags: "",
                input: "abba",
                start: 0,
            },
            Case {
                pattern: "(a)(b)?\\2",
                flags: "",
                input: "abb",
                start: 0,
            },
            Case {
                pattern: "(a)?\\1b",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "\\1(a)\\1",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(a)|(b)",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "((a)|(b))",
                flags: "",
                input: "b",
                start: 0,
            },
            Case {
                pattern: "((a)?b)*",
                flags: "",
                input: "abab",
                start: 0,
            },
            Case {
                pattern: "((a)?b)*",
                flags: "",
                input: "bab",
                start: 0,
            },
            Case {
                pattern: "(?:(a)|(b))*",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(a)\\1*",
                flags: "",
                input: "aaaa",
                start: 0,
            },
            Case {
                pattern: "(a*)\\1*",
                flags: "",
                input: "aaaa",
                start: 0,
            },
            Case {
                pattern: "(a|ab)+?",
                flags: "",
                input: "abab",
                start: 0,
            },
            Case {
                pattern: "(?:a|b)*?b",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "a??a",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "a*?a",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "a+?a",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "a{1,3}?a",
                flags: "",
                input: "aaaa",
                start: 0,
            },
            Case {
                pattern: "a{2,}?a",
                flags: "",
                input: "aaaa",
                start: 0,
            },
            Case {
                pattern: "\\b\\w+\\b",
                flags: "",
                input: " a_1 ",
                start: 0,
            },
            Case {
                pattern: "\\B\\w",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "^.",
                flags: "m",
                input: "\r\na",
                start: 0,
            },
            Case {
                pattern: "^.",
                flags: "m",
                input: "\u{2028}a",
                start: 0,
            },
            Case {
                pattern: "^.",
                flags: "m",
                input: "\u{2029}a",
                start: 0,
            },
            Case {
                pattern: ".$",
                flags: "m",
                input: "a\r",
                start: 0,
            },
            Case {
                pattern: ".$",
                flags: "m",
                input: "a\u{2028}",
                start: 0,
            },
            Case {
                pattern: ".",
                flags: "",
                input: "\r",
                start: 0,
            },
            Case {
                pattern: ".",
                flags: "",
                input: "\u{2028}",
                start: 0,
            },
            Case {
                pattern: ".",
                flags: "",
                input: "\u{2029}",
                start: 0,
            },
            Case {
                pattern: "\\s+",
                flags: "",
                input: "\t\n\u{b}\u{c}\r \u{a0}\u{1680}",
                start: 0,
            },
            Case {
                pattern: "\\S+",
                flags: "",
                input: " \t abc",
                start: 0,
            },
            Case {
                pattern: "[a^]",
                flags: "",
                input: "^a",
                start: 0,
            },
            Case {
                pattern: "[^\\]]",
                flags: "",
                input: "]x",
                start: 0,
            },
            Case {
                pattern: "[.-/]+",
                flags: "",
                input: "./0",
                start: 0,
            },
            Case {
                pattern: "[\\0-\\x1f]+",
                flags: "",
                input: "\u{1f}x",
                start: 0,
            },
            Case {
                pattern: "[\\b]",
                flags: "",
                input: "\u{8}",
                start: 0,
            },
            Case {
                pattern: "[\\B]",
                flags: "",
                input: "B",
                start: 0,
            },
            Case {
                pattern: "[\\d-\\w]+",
                flags: "",
                input: "-_a1",
                start: 0,
            },
            Case {
                pattern: "[\\w-\\d]+",
                flags: "",
                input: "-_a1",
                start: 0,
            },
            Case {
                pattern: "[a-b-c]+",
                flags: "",
                input: "abc-",
                start: 0,
            },
            Case {
                pattern: "[--0]+",
                flags: "",
                input: "/-0",
                start: 0,
            },
            Case {
                pattern: "[a-a]+",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "(é)\\1",
                flags: "i",
                input: "éÉ",
                start: 0,
            },
            Case {
                pattern: "(Σ)\\1",
                flags: "i",
                input: "Σς",
                start: 0,
            },
            Case {
                pattern: "[é]",
                flags: "i",
                input: "É",
                start: 0,
            },
            Case {
                pattern: "[É]",
                flags: "i",
                input: "é",
                start: 0,
            },
            Case {
                pattern: "[a-z]",
                flags: "i",
                input: "A",
                start: 0,
            },
            Case {
                pattern: "[^a-z]",
                flags: "i",
                input: "A",
                start: 0,
            },
            Case {
                pattern: "[\\w]",
                flags: "i",
                input: "K",
                start: 0,
            },
            Case {
                pattern: "[\\W]",
                flags: "i",
                input: "k",
                start: 0,
            },
            Case {
                pattern: "\\u00e9",
                flags: "i",
                input: "É",
                start: 0,
            },
            Case {
                pattern: "\\c_",
                flags: "",
                input: "\\c_",
                start: 0,
            },
            Case {
                pattern: "[\\c_]",
                flags: "",
                input: "\u{1f}",
                start: 0,
            },
            Case {
                pattern: "\\cA",
                flags: "",
                input: "\u{1}",
                start: 0,
            },
            Case {
                pattern: "[\\cA]",
                flags: "",
                input: "\u{1}",
                start: 0,
            },
            Case {
                pattern: "\\x4",
                flags: "",
                input: "x4",
                start: 0,
            },
            Case {
                pattern: "\\u004",
                flags: "",
                input: "u004",
                start: 0,
            },
            Case {
                pattern: "\\08",
                flags: "",
                input: "\u{0}8",
                start: 0,
            },
            Case {
                pattern: "\\018",
                flags: "",
                input: "\u{1}8",
                start: 0,
            },
            Case {
                pattern: "\\377",
                flags: "",
                input: "\u{ff}",
                start: 0,
            },
            Case {
                pattern: "\\400",
                flags: "",
                input: " 0",
                start: 0,
            },
            Case {
                pattern: "\\1",
                flags: "",
                input: "\u{1}",
                start: 0,
            },
            Case {
                pattern: "\\11",
                flags: "",
                input: "\u{9}",
                start: 0,
            },
            Case {
                pattern: "\\118",
                flags: "",
                input: "\u{9}8",
                start: 0,
            },
            Case {
                pattern: "$",
                flags: "y",
                input: "a",
                start: 1,
            },
            Case {
                pattern: "^$",
                flags: "y",
                input: "",
                start: 0,
            },
            Case {
                pattern: "a",
                flags: "g",
                input: "ba",
                start: 2,
            },
            Case {
                pattern: "a",
                flags: "",
                input: "ba",
                start: 2,
            },
            Case {
                pattern: "^a",
                flags: "y",
                input: "ba",
                start: 1,
            },
            Case {
                pattern: "a",
                flags: "gy",
                input: "ba",
                start: 1,
            },
            Case {
                pattern: "(a?){2}",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "(a?){2}",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "(a?){2}",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(a?){0,2}",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "(?:){2}",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "((a)|b){0}",
                flags: "",
                input: "",
                start: 0,
            },
            Case {
                pattern: "(a)((b)|c){0}\\2",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "a*",
                flags: "y",
                input: "ba",
                start: 1,
            },
            Case {
                pattern: "a*",
                flags: "g",
                input: "ba",
                start: 1,
            },
            Case {
                pattern: "a*",
                flags: "y",
                input: "ba",
                start: 2,
            },
            Case {
                pattern: "ß",
                flags: "i",
                input: "ẞ",
                start: 0,
            },
            Case {
                pattern: "[ß]",
                flags: "i",
                input: "ẞ",
                start: 0,
            },
            Case {
                pattern: "µ",
                flags: "i",
                input: "μ",
                start: 0,
            },
            Case {
                pattern: "µ",
                flags: "i",
                input: "Μ",
                start: 0,
            },
            Case {
                pattern: "[µ]",
                flags: "i",
                input: "Μ",
                start: 0,
            },
            Case {
                pattern: "İ",
                flags: "i",
                input: "i",
                start: 0,
            },
            Case {
                pattern: "ı",
                flags: "i",
                input: "I",
                start: 0,
            },
            Case {
                pattern: "ǅ",
                flags: "i",
                input: "Ǆ",
                start: 0,
            },
            Case {
                pattern: "ǅ",
                flags: "i",
                input: "ǆ",
                start: 0,
            },
            Case {
                pattern: "ﬀ",
                flags: "i",
                input: "FF",
                start: 0,
            },
            Case {
                pattern: "\u{212b}",
                flags: "i",
                input: "Å",
                start: 0,
            },
            Case {
                pattern: "(?=(a+))a",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(?=(a+))a\\1",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "(?=(a+))\\1",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "(?!(a)b)(a)c",
                flags: "",
                input: "ac",
                start: 0,
            },
            Case {
                pattern: "(?!(a+))",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "(?=(a|ab))ab",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(?!a)b",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(?=)a",
                flags: "",
                input: "a",
                start: 0,
            },
            Case {
                pattern: "(?=(a))(?=\\1)",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(?=(a+?))a",
                flags: "",
                input: "aaa",
                start: 0,
            },
            Case {
                pattern: "(?=a)",
                flags: "y",
                input: "ba",
                start: 1,
            },
            Case {
                pattern: "(?=(a))\\1",
                flags: "i",
                input: "A",
                start: 0,
            },
            Case {
                pattern: "(?:(?=(a))a)+",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(?=(a)\\1)",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: "(?!(a)\\1)",
                flags: "",
                input: "aa",
                start: 0,
            },
            Case {
                pattern: ".",
                flags: "u",
                input: "😀",
                start: 0,
            },
            Case {
                pattern: "..",
                flags: "u",
                input: "😀",
                start: 0,
            },
            Case {
                pattern: ".+",
                flags: "u",
                input: "a😀b",
                start: 0,
            },
            Case {
                pattern: "😀+",
                flags: "u",
                input: "😀😀x",
                start: 0,
            },
            Case {
                pattern: "[😀-😃]+",
                flags: "u",
                input: "😀😁😃x",
                start: 0,
            },
            Case {
                pattern: "\\u{1f600}",
                flags: "u",
                input: "a😀b",
                start: 0,
            },
            Case {
                pattern: "\\uD83D\\uDE00",
                flags: "u",
                input: "a😀b",
                start: 0,
            },
            Case {
                pattern: "\\uD83D\\u{DE00}",
                flags: "u",
                input: "😀",
                start: 0,
            },
            Case {
                pattern: "(😀)(😁)",
                flags: "u",
                input: "😀😁",
                start: 0,
            },
            Case {
                pattern: "(😀)\\1",
                flags: "u",
                input: "😀😀",
                start: 0,
            },
            Case {
                pattern: "(𐐀)\\1",
                flags: "iu",
                input: "𐐀𐐨",
                start: 0,
            },
            Case {
                pattern: "k",
                flags: "iu",
                input: "K",
                start: 0,
            },
            Case {
                pattern: "s",
                flags: "iu",
                input: "ſ",
                start: 0,
            },
            Case {
                pattern: "i",
                flags: "iu",
                input: "ı",
                start: 0,
            },
            Case {
                pattern: "a",
                flags: "gu",
                input: "a😀a",
                start: 2,
            },
            Case {
                pattern: "😀",
                flags: "yu",
                input: "a😀",
                start: 2,
            },
            Case {
                pattern: "(?:)",
                flags: "gu",
                input: "😀",
                start: 1,
            },
            Case {
                pattern: "\\D",
                flags: "u",
                input: "😀",
                start: 0,
            },
            Case {
                pattern: "[\\uD800-\\uDFFF]",
                flags: "u",
                input: "😀",
                start: 0,
            },
            Case {
                pattern: "(?<a>x)(?<b>y)",
                flags: "",
                input: "xy",
                start: 0,
            },
            Case {
                pattern: "(?<a>xy)\\k<a>",
                flags: "",
                input: "xyxy",
                start: 0,
            },
            Case {
                pattern: "\\k<a>(?<a>x)",
                flags: "",
                input: "x",
                start: 0,
            },
            Case {
                pattern: "(?<a>x)|(?<a>y)",
                flags: "",
                input: "y",
                start: 0,
            },
            Case {
                pattern: "(?<a>x)|(?<a>y)\\k<a>",
                flags: "",
                input: "yy",
                start: 0,
            },
            Case {
                pattern: "(?<a>x)?(?<b>y)",
                flags: "",
                input: "y",
                start: 0,
            },
            Case {
                pattern: "(?<a>😀)\\k<a>",
                flags: "u",
                input: "😀😀",
                start: 0,
            },
            Case {
                pattern: "(?<=a)b",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(?<!a)b",
                flags: "",
                input: "cb",
                start: 0,
            },
            Case {
                pattern: "(?<=(a+))b",
                flags: "",
                input: "aaab",
                start: 0,
            },
            Case {
                pattern: "(?<=(a|b){2})c",
                flags: "",
                input: "abc",
                start: 0,
            },
            Case {
                pattern: "(?<=(b|ab))c",
                flags: "",
                input: "abc",
                start: 0,
            },
            Case {
                pattern: "(?<=((a)|(b)))c",
                flags: "",
                input: "abc",
                start: 0,
            },
            Case {
                pattern: "(?<!(a))b",
                flags: "",
                input: "cb",
                start: 0,
            },
            Case {
                pattern: "(?<=a*)b",
                flags: "",
                input: "aaab",
                start: 0,
            },
            Case {
                pattern: "(?<=😀)b",
                flags: "u",
                input: "😀b",
                start: 0,
            },
            Case {
                pattern: "(?<=(😀))b",
                flags: "u",
                input: "😀b",
                start: 0,
            },
            Case {
                pattern: "(?i:[a-z])",
                flags: "",
                input: "A",
                start: 0,
            },
            Case {
                pattern: "(?i:a)b",
                flags: "",
                input: "AB",
                start: 0,
            },
            Case {
                pattern: "(?i:a(?-i:b)c)",
                flags: "",
                input: "AbC",
                start: 0,
            },
            Case {
                pattern: "(?m:^a$)",
                flags: "",
                input: "x\na\ny",
                start: 0,
            },
            Case {
                pattern: "(?s:.)",
                flags: "",
                input: "\n",
                start: 0,
            },
            Case {
                pattern: "(?i:a)+",
                flags: "",
                input: "AaA",
                start: 0,
            },
            Case {
                pattern: "(?i:([a-z]))",
                flags: "",
                input: "A",
                start: 0,
            },
            Case {
                pattern: "(a)(?i:\\1)",
                flags: "",
                input: "aA",
                start: 0,
            },
            Case {
                pattern: "(?<=(?i:a))b",
                flags: "",
                input: "Ab",
                start: 0,
            },
            Case {
                pattern: "(?<=(a)\\1)b",
                flags: "",
                input: "aab",
                start: 0,
            },
            Case {
                pattern: "(?<=(a)\\1)b",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(?<=(x\\1)(ab))c",
                flags: "",
                input: "xabc",
                start: 0,
            },
            Case {
                pattern: "(?<=((?:\\3|b))(?<=\\2(a))(aa)).",
                flags: "",
                input: "aaaax",
                start: 0,
            },
            Case {
                pattern: "(a)?b(?<=\\1\\1b)",
                flags: "",
                input: "aab",
                start: 0,
            },
            Case {
                pattern: "(?<=\\1{2}(a))b",
                flags: "",
                input: "xaab",
                start: 0,
            },
            Case {
                pattern: "(?<=x\\1*(a))b",
                flags: "",
                input: "xaaab",
                start: 0,
            },
            Case {
                pattern: "(?<=(?<n>a)|(?<n>b))\\k<n>",
                flags: "",
                input: "bb",
                start: 0,
            },
            Case {
                pattern: "(?<=\\k<n>{2}(?<n>a)|\\k<n>{2}(?<n>b))c",
                flags: "",
                input: "abbc",
                start: 0,
            },
            Case {
                pattern: "(?:(?<x>a)|(?<x>b)){2}",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(?:^(a)|\\1(a)|(ab)){2}",
                flags: "",
                input: "aab",
                start: 0,
            },
            Case {
                pattern: "(?!(a){2}).",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(?:(?=(a)(b))xy|ab)",
                flags: "",
                input: "ab",
                start: 0,
            },
            Case {
                pattern: "(?:(?<A>a)|(?<A>b)*)\\k<A>",
                flags: "",
                input: "bb",
                start: 0,
            },
            Case {
                pattern: "(?<=(a)(b))\\2\\1",
                flags: "",
                input: "abba",
                start: 0,
            },
            Case {
                pattern: "(?<=([ab])+)c",
                flags: "",
                input: "abc",
                start: 0,
            },
            Case {
                pattern: "(?<a>x)\\k<\\u0061>",
                flags: "",
                input: "xx",
                start: 0,
            },
            Case {
                pattern: "\\k<a-b>",
                flags: "",
                input: "k<a-b>",
                start: 0,
            },
            Case {
                pattern: "(?:(?<x>a)|(?<x>b)\\k<x>)+",
                flags: "",
                input: "abba",
                start: 0,
            },
            Case {
                pattern: "^a",
                flags: "m",
                input: "x\na",
                start: 0,
            },
            Case {
                pattern: "^",
                flags: "m",
                input: "a\nb",
                start: 0,
            },
            Case {
                pattern: "a|b",
                flags: "",
                input: "cba",
                start: 0,
            },
            Case {
                pattern: "(?=a)a",
                flags: "",
                input: "ba",
                start: 0,
            },
            Case {
                pattern: "é",
                flags: "i",
                input: "xÉ",
                start: 0,
            },
            Case {
                pattern: "😀x",
                flags: "u",
                input: "a😀x",
                start: 0,
            },
            Case {
                pattern: "^abc",
                flags: "g",
                input: "xabc",
                start: 1,
            },
            Case {
                pattern: "ab",
                flags: "y",
                input: "ba",
                start: 1,
            },
        ];

        let native = run_native(&cases);

        for (index, case) in cases.iter().enumerate() {
            let pattern = Regex::new(case.pattern, case.flags).unwrap_or_else(|error| {
                panic!(
                    "case {index} pattern {:?} flags {:?} compile error: {error}",
                    case.pattern, case.flags
                )
            });
            let input: Vec<u16> = case.input.encode_utf16().collect();
            let ours = pattern.exec(&input, case.start).unwrap_or_else(|error| {
                panic!("case {index} ({:?}) match error: {error}", case.pattern)
            });
            let expected = &native[index];
            match (&ours, expected) {
                (None, None) => {}
                (Some(ours), Some(expected)) => {
                    assert_eq!(
                        (ours.start, ours.end),
                        (expected.start, expected.end),
                        "case {index} ({:?} flags {:?} input {:?})",
                        case.pattern,
                        case.flags,
                        case.input
                    );
                    assert_eq!(
                        ours.captures.len(),
                        expected.captures.len(),
                        "capture count for case {index} ({:?})",
                        case.pattern
                    );
                    for slot in 0..ours.captures.len() {
                        assert_eq!(
                            ours.captures[slot], expected.captures[slot],
                            "capture {slot} for case {index} ({:?} flags {:?} input {:?})",
                            case.pattern, case.flags, case.input
                        );
                    }
                }
                _ => panic!(
                    "case {index} ({:?} flags {:?} input {:?} start {}) ours={:?} native={:?}",
                    case.pattern,
                    case.flags,
                    case.input,
                    case.start,
                    ours.as_ref().map(|m| (m.start, m.end)),
                    expected.as_ref().map(|m| (m.start, m.end))
                ),
            }
        }
    }

    struct NativeMatch {
        start: usize,
        end: usize,
        captures: Vec<CaptureSlot>,
    }

    fn run_native(cases: &[impl NativeCase]) -> Vec<Option<NativeMatch>> {
        use std::io::Write;
        use std::process::Command;

        let executable = std::env::var("NATIVE_JSC")
            .expect("set NATIVE_JSC to a JavaScriptCore shell to run the differential test");
        let mut source = String::from("const cases = [\n");
        for case in cases {
            source.push('[');
            source.push_str(&js_string(case.pattern().encode_utf16()));
            source.push(',');
            source.push_str(&js_string(case.flags().encode_utf16()));
            source.push(',');
            source.push_str(&js_string(case.input().encode_utf16()));
            source.push(',');
            source.push_str(&case.start().to_string());
            source.push_str("],\n");
        }
        source.push_str(
            r#"];
for (let i = 0; i < cases.length; ++i) {
    const re = new RegExp(cases[i][0], cases[i][1] + 'd');
    re.lastIndex = cases[i][3];
    const m = re.exec(cases[i][2]);
    if (m === null) {
        print(i + '|null');
        continue;
    }
    const out = [i, m.index, m.index + m[0].length, m.length];
    for (let j = 0; j < m.length; ++j) {
        const r = m.indices[j];
        out.push(r === undefined ? 'u' : (r[0] + ',' + r[1]));
    }
    print(out.join('|'));
}
"#,
        );

        let path = std::env::temp_dir().join(format!(
            "jsc-rs-yarr-differential-{}.js",
            std::process::id()
        ));
        {
            let mut file = std::fs::File::create(&path).expect("create differential script");
            file.write_all(source.as_bytes())
                .expect("write differential script");
        }
        let output = Command::new(&executable)
            .arg(&path)
            .output()
            .unwrap_or_else(|error| panic!("failed to run NATIVE_JSC={executable}: {error}"));
        let _ = std::fs::remove_file(&path);
        assert!(
            output.status.success(),
            "NATIVE_JSC={executable} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let stdout = String::from_utf8(output.stdout).expect("native output is UTF-8");
        let mut results: Vec<Option<NativeMatch>> = (0..cases.len()).map(|_| None).collect();
        let mut seen = vec![false; cases.len()];
        for line in stdout.lines().filter(|line| !line.is_empty()) {
            let fields: Vec<&str> = line.split('|').collect();
            let index: usize = fields[0].parse().expect("native case index");
            assert!(
                index < cases.len(),
                "native case index out of range: {index}"
            );
            assert!(!seen[index], "native reported case {index} more than once");
            seen[index] = true;
            if fields[1] == "null" {
                continue;
            }
            let start: usize = fields[1].parse().expect("native match start");
            let end: usize = fields[2].parse().expect("native match end");
            let capture_count: usize = fields[3].parse().expect("native capture count");
            assert_eq!(fields.len(), capture_count + 4, "native line: {line}");
            let mut captures = Vec::with_capacity(capture_count);
            for field in &fields[4..] {
                if *field == "u" {
                    captures.push(None);
                } else {
                    let (begin, finish) = field.split_once(',').expect("capture span");
                    captures.push(Some((
                        begin.parse().expect("capture begin"),
                        finish.parse().expect("capture end"),
                    )));
                }
            }
            results[index] = Some(NativeMatch {
                start,
                end,
                captures,
            });
        }
        assert!(
            seen.iter().all(|reported| *reported),
            "native did not report every differential case"
        );
        results
    }

    trait NativeCase {
        fn pattern(&self) -> &str;
        fn flags(&self) -> &str;
        fn input(&self) -> &str;
        fn start(&self) -> usize;
    }

    fn js_string(units: impl Iterator<Item = u16>) -> String {
        let mut out = String::from("\"");
        for unit in units {
            out.push_str("\\u");
            out.push_str(&format!("{unit:04x}"));
        }
        out.push('"');
        out
    }
}
