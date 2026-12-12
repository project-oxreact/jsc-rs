//! Legacy ECMAScript regular expressions, adapted from WebKit's Yarr.
//!
//! This module ports the baseline (non-Unicode) syntax accepted by
//! `Source/JavaScriptCore/yarr/YarrParser.h` and a backtracking interpreter for
//! that syntax following `YarrInterpreter.cpp`. Patterns and input are UTF-16
//! code units, matching the legacy matching rules where a surrogate is an
//! ordinary code unit. All offsets are checked slice indices; there is no
//! unsafe code.
//!
//! Supported syntax:
//! - literals, `.`, character classes and class escapes;
//! - `^`, `$`, `\b`, `\B`;
//! - capturing and non-capturing groups, alternation;
//! - positive and negative lookahead, `(?=...)` and `(?!...)`;
//! - greedy and lazy `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}`;
//! - legacy escapes, including octal/hex/control escapes and numbered
//!   backreferences;
//! - `d`, `g`, `i`, `m`, `s`, and `y` flags.
//!
//! Lookbehind, named groups and backreferences, inline modifiers, and the
//! Unicode (`u`) / Unicode Sets (`v`) flags are rejected with
//! [`CompileError::Unsupported`] rather than silently approximated.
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

use std::error::Error;
use std::fmt::{self, Display, Formatter};

/// The same source-size limit as `YarrParser::maxPatternSize`.
const MAX_PATTERN_SIZE: usize = 1024 * 1024;

/// `quantifyInfinite` in `Yarr.h`.
const QUANTIFY_INFINITE: usize = u32::MAX as usize;

/// Flags understood by the interpreter. `has_indices` is accepted but does not
/// change matching, matching `Yarr`'s `d` flag.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Flags {
    pub has_indices: bool,
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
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
                'y' => std::mem::replace(&mut parsed.sticky, true),
                'u' | 'v' => return Err(CompileError::Unsupported("Unicode flags")),
                _ => return Err(CompileError::InvalidRegularExpressionFlags),
            };
            if duplicate {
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
    Unsupported(&'static str),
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

/// Work and recursion limits for one match attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub max_steps: u64,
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

#[derive(Clone, Debug)]
struct CharacterClass {
    ranges: Vec<(u16, u16)>,
    negated: bool,
}

impl CharacterClass {
    fn matches(&self, ch: u16, ignore_case: bool) -> bool {
        let target = if ignore_case { canonicalize(ch) } else { ch };
        let inside = self
            .ranges
            .iter()
            .any(|&(lo, hi)| lo <= target && target <= hi);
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
    fn ranges(self) -> Vec<(u16, u16)> {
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

const DIGIT_RANGES: [(u16, u16); 1] = [(b'0' as u16, b'9' as u16)];
const WORD_RANGES: [(u16, u16); 4] = [
    (b'0' as u16, b'9' as u16),
    (b'A' as u16, b'Z' as u16),
    (b'_' as u16, b'_' as u16),
    (b'a' as u16, b'z' as u16),
];
const SPACE_RANGES: [(u16, u16); 10] = [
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
const NEWLINE_RANGES: [(u16, u16); 3] = [(0x000a, 0x000a), (0x000d, 0x000d), (0x2028, 0x2029)];

fn complement_ranges(ranges: &[(u16, u16)]) -> Vec<(u16, u16)> {
    let mut out = Vec::new();
    let mut next = 0u32;
    for &(lo, hi) in ranges {
        if next < lo as u32 {
            out.push((next as u16, lo - 1));
        }
        next = hi as u32 + 1;
    }
    if next <= u16::MAX as u32 {
        out.push((next as u16, u16::MAX));
    }
    out
}

fn normalize_ranges(mut ranges: Vec<(u16, u16)>, ignore_case: bool) -> Vec<(u16, u16)> {
    if ignore_case {
        let mut canonical = Vec::with_capacity(ranges.len());
        for &(lo, hi) in &ranges {
            for ch in lo..=hi {
                let folded = canonicalize(ch);
                canonical.push((folded, folded));
            }
        }
        ranges.extend(canonical);
    }

    ranges.sort_unstable();
    let mut merged: Vec<(u16, u16)> = Vec::with_capacity(ranges.len());
    for (lo, hi) in ranges {
        if let Some(last) = merged.last_mut()
            && last.1 as u32 + 1 >= lo as u32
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

fn is_line_terminator(ch: u16) -> bool {
    NEWLINE_RANGES.iter().any(|&(lo, hi)| lo <= ch && ch <= hi)
}

fn is_word_character(ch: u16) -> bool {
    WORD_RANGES.iter().any(|&(lo, hi)| lo <= ch && ch <= hi)
}

/// `Canonicalize` from ES2015 21.2.2.8.2, as generated by
/// `YarrCanonicalizeUCS2.js`. A lone surrogate has no case mapping.
fn canonicalize(ch: u16) -> u16 {
    if (0xd800..=0xdfff).contains(&ch) {
        return ch;
    }
    let Some(character) = char::from_u32(ch as u32) else {
        return ch;
    };
    let mut upper = character.to_uppercase();
    let Some(first) = upper.next() else {
        return ch;
    };
    if upper.next().is_some() || first as u32 > u16::MAX as u32 {
        return ch;
    }
    let mapped = first as u16;
    if ch >= 128 && mapped < 128 {
        return ch;
    }
    mapped
}

fn canonically_equivalent(a: u16, b: u16) -> bool {
    a == b || canonicalize(a) == canonicalize(b)
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Char(u16),
    Any,
    Class(CharacterClass),
    Start,
    End,
    WordBoundary(bool),
    BackRef(usize),
    Lookahead { positive: bool, body: Box<Node> },
    Group { index: usize, body: Box<Node> },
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

fn sequence(mut nodes: Vec<Node>) -> Node {
    match nodes.len() {
        0 => Node::Empty,
        1 => nodes.pop().expect("one node"),
        _ => Node::Concat(nodes),
    }
}

fn capture_span(node: &Node) -> Option<(usize, usize)> {
    match node {
        Node::Group { index, body } => {
            let (first, last) = capture_span(body).unwrap_or((*index, *index));
            Some(((*index).min(first), (*index).max(last)))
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
        Node::Lookahead { body, .. } => capture_span(body),
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct Program {
    body: Node,
    group_count: usize,
    flags: Flags,
}

#[derive(Clone, Debug)]
struct Parsed {
    body: Node,
    group_count: usize,
    max_backreference: usize,
}

#[derive(Clone, Copy, Debug)]
enum Escaped {
    Literal(u16),
    BuiltIn(BuiltInClass),
    WordBoundary(bool),
    BackReference(usize),
}

#[derive(Clone, Debug, Default)]
struct ClassBuilder {
    ranges: Vec<(u16, u16)>,
    state: ClassState,
    pending: Option<u16>,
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
    fn add_range(&mut self, lo: u16, hi: u16) {
        self.ranges.push((lo, hi));
    }

    fn add_character(&mut self, ch: u16) {
        self.ranges.push((ch, ch));
    }

    fn add_class(&mut self, class: BuiltInClass) {
        self.ranges.extend(class.ranges());
    }

    fn push_character(&mut self, ch: u16, hyphen_is_range: bool) -> Result<(), CompileError> {
        match self.state {
            ClassState::AfterClass => {
                if hyphen_is_range && ch == b'-' as u16 {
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
                if hyphen_is_range && ch == b'-' as u16 {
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
                self.add_character(ch);
                self.state = ClassState::Empty;
            }
        }
        Ok(())
    }

    fn push_class(&mut self, class: BuiltInClass) {
        match self.state {
            ClassState::Cached => {
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
                self.add_class(class);
                self.state = ClassState::AfterClass;
            }
            ClassState::Empty | ClassState::AfterClass => {
                self.add_class(class);
                self.state = ClassState::AfterClass;
            }
            ClassState::CachedHyphen => {
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
                self.add_character(b'-' as u16);
                self.add_class(class);
                self.state = ClassState::Empty;
            }
            ClassState::AfterClassHyphen => {
                self.add_class(class);
                self.state = ClassState::Empty;
            }
        }
    }

    fn finish(mut self, negated: bool, ignore_case: bool) -> CharacterClass {
        match self.state {
            ClassState::Cached => {
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
            }
            ClassState::CachedHyphen => {
                let previous = self.pending.take().expect("cached character");
                self.add_character(previous);
                self.add_character(b'-' as u16);
            }
            _ => {}
        }
        CharacterClass {
            ranges: normalize_ranges(self.ranges, ignore_case),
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
        })
    }

    fn parse_alternation(&mut self) -> Result<Node, CompileError> {
        let mut alternatives = vec![self.parse_concatenation()?];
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
        let mut nodes = Vec::new();
        let mut last_was_atom = false;

        while let Some(ch) = self.peek() {
            match u8::try_from(ch).ok() {
                Some(b'|') | Some(b')') => break,
                Some(byte @ (b'*' | b'+' | b'?')) => {
                    self.index += 1;
                    let (min, max) = match byte {
                        b'*' => (0, QUANTIFY_INFINITE),
                        b'+' => (1, QUANTIFY_INFINITE),
                        _ => (0, 1),
                    };
                    if !last_was_atom {
                        return Err(CompileError::QuantifierWithoutAtom);
                    }
                    let body = nodes.pop().expect("quantified atom");
                    let greedy = !self.eat(b'?');
                    let captures = capture_span(&body);
                    nodes.push(Node::Repeat(RepeatSpec {
                        body: Box::new(body),
                        min,
                        max,
                        greedy,
                        captures,
                    }));
                    last_was_atom = false;
                }
                Some(b'{') => {
                    let saved = self.index;
                    if let Some((min, max)) = self.try_parse_braced_quantifier()? {
                        if !last_was_atom {
                            return Err(CompileError::QuantifierWithoutAtom);
                        }
                        let body = nodes.pop().expect("quantified atom");
                        let greedy = !self.eat(b'?');
                        let captures = capture_span(&body);
                        nodes.push(Node::Repeat(RepeatSpec {
                            body: Box::new(body),
                            min,
                            max,
                            greedy,
                            captures,
                        }));
                        last_was_atom = false;
                    } else {
                        self.index = saved;
                        self.index += 1;
                        nodes.push(Node::Char(ch));
                        last_was_atom = true;
                    }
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
                    let escaped = self.parse_escape(false)?;
                    let (node, atom) = match escaped {
                        Escaped::Literal(character) => (Node::Char(character), true),
                        Escaped::BuiltIn(class) => (
                            Node::Class(CharacterClass {
                                ranges: normalize_ranges(class.ranges(), self.flags.ignore_case),
                                negated: false,
                            }),
                            true,
                        ),
                        Escaped::WordBoundary(invert) => (Node::WordBoundary(invert), false),
                        Escaped::BackReference(index) => (Node::BackRef(index), true),
                    };
                    nodes.push(node);
                    last_was_atom = atom;
                }
                Some(b'(') => {
                    nodes.push(self.parse_group()?);
                    last_was_atom = true;
                }
                _ => {
                    self.index += 1;
                    nodes.push(Node::Char(ch));
                    last_was_atom = true;
                }
            }
        }

        Ok(sequence(nodes))
    }

    fn parse_group(&mut self) -> Result<Node, CompileError> {
        debug_assert_eq!(self.peek(), Some(b'(' as u16));
        self.index += 1;

        if self.eat(b'?') {
            match self.peek().and_then(|ch| u8::try_from(ch).ok()) {
                Some(b':') => {
                    self.index += 1;
                    let body = self.parse_alternation()?;
                    self.expect(b')')?;
                    Ok(body)
                }
                Some(b'=') | Some(b'!') => {
                    let positive = self.peek() == Some(b'=' as u16);
                    self.index += 1;
                    let body = self.parse_alternation()?;
                    self.expect(b')')?;
                    Ok(Node::Lookahead {
                        positive,
                        body: Box::new(body),
                    })
                }
                Some(b'<') => {
                    self.index += 1;
                    match self.peek().and_then(|ch| u8::try_from(ch).ok()) {
                        Some(b'=') | Some(b'!') => {
                            Err(CompileError::Unsupported("lookbehind assertions"))
                        }
                        _ => Err(CompileError::Unsupported("named capture groups")),
                    }
                }
                Some(b'i' | b'm' | b's' | b'-') => Err(CompileError::Unsupported(
                    "inline regular expression modifiers",
                )),
                _ => Err(CompileError::ParenthesesTypeInvalid),
            }
        } else {
            self.group_count += 1;
            let index = self.group_count;
            let body = self.parse_alternation()?;
            self.expect(b')')?;
            Ok(Node::Group {
                index,
                body: Box::new(body),
            })
        }
    }

    fn parse_character_class(&mut self) -> Result<Node, CompileError> {
        debug_assert_eq!(self.peek(), Some(b'[' as u16));
        self.index += 1;
        let negated = self.eat(b'^');
        let mut builder = ClassBuilder::default();

        while let Some(ch) = self.peek() {
            match u8::try_from(ch).ok() {
                Some(b']') => {
                    self.index += 1;
                    return Ok(Node::Class(builder.finish(negated, self.flags.ignore_case)));
                }
                Some(b'\\') => {
                    self.index += 1;
                    match self.parse_escape(true)? {
                        Escaped::Literal(character) => {
                            builder.push_character(character, false)?;
                        }
                        Escaped::BuiltIn(class) => builder.push_class(class),
                        Escaped::WordBoundary(_) | Escaped::BackReference(_) => {
                            unreachable!("character class escape returned a non-class value")
                        }
                    }
                }
                _ => {
                    self.index += 1;
                    builder.push_character(ch, true)?;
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
            return Ok(Escaped::Literal(ch));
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
                    Ok(Escaped::Literal(b'B' as u16))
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
                    Ok(Escaped::Literal(self.consume_octal(2)))
                } else {
                    Ok(Escaped::Literal(0))
                }
            }
            b'1'..=b'9' => {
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
                    Ok(Escaped::Literal(self.consume_octal(3)))
                } else {
                    Ok(Escaped::Literal(self.consume()))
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
                        || (in_class && (code.is_ascii_digit() || code == b'_')))
                {
                    self.index += 1;
                    return Ok(Escaped::Literal(control & 0x1f));
                }
                self.index = saved;
                Ok(Escaped::Literal(b'\\' as u16))
            }
            b'x' => {
                self.index += 1;
                Ok(Escaped::Literal(self.try_hex(2).unwrap_or(b'x' as u16)))
            }
            b'u' => {
                self.index += 1;
                Ok(Escaped::Literal(self.try_hex(4).unwrap_or(b'u' as u16)))
            }
            b'k' => {
                self.index += 1;
                if !in_class && self.peek() == Some(b'<' as u16) {
                    Err(CompileError::Unsupported("named backreferences"))
                } else {
                    Ok(Escaped::Literal(b'k' as u16))
                }
            }
            _ => {
                self.index += 1;
                Ok(Escaped::Literal(ch))
            }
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

/// A compiled legacy ECMAScript regular expression.
#[derive(Clone, Debug)]
pub struct Regex {
    program: Program,
    limits: Limits,
}

impl Regex {
    /// Compile a UTF-16 pattern with a parsed flags value.
    pub fn new_utf16(pattern: &[u16], flags: Flags) -> Result<Self, CompileError> {
        let first = Parser::new(pattern, flags, usize::MAX).parse()?;
        let parsed = if first.max_backreference > first.group_count {
            Parser::new(pattern, flags, first.group_count).parse()?
        } else {
            first
        };
        Ok(Self {
            program: Program {
                body: parsed.body,
                group_count: parsed.group_count,
                flags,
            },
            limits: Limits::default(),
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

    pub fn group_count(&self) -> usize {
        self.program.group_count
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
    pub fn exec_from(&self, input: &[u16], start: usize) -> Result<Option<Match>, MatchError> {
        if start > input.len() {
            return Ok(None);
        }

        let sticky = self.program.flags.sticky;
        let mut position = start;
        loop {
            if let Some(matched) = self.match_at(input, position)? {
                return Ok(Some(matched));
            }
            if sticky || position == input.len() {
                return Ok(None);
            }
            position += 1;
        }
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

    fn match_at(&self, input: &[u16], start: usize) -> Result<Option<Match>, MatchError> {
        let mut context = Context {
            input,
            captures: vec![None; self.program.group_count + 1],
            steps: 0,
            depth: 0,
            limits: self.limits,
            limit_hit: None,
            end: None,
        };

        let mut accept = |context: &mut Context<'_>, end: usize| {
            context.end = Some(end);
            true
        };
        let matched = self
            .program
            .match_node(&self.program.body, &mut context, start, &mut accept);

        if !matched {
            if let Some(error) = context.limit_hit {
                return Err(error);
            }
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
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if !context.enter() {
            return false;
        }
        if !context.step() {
            context.leave();
            return false;
        }
        let result = self.match_node_inner(node, context, position, continuation);
        context.leave();
        result
    }

    fn match_node_inner(
        &self,
        node: &Node,
        context: &mut Context<'_>,
        position: usize,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        match node {
            Node::Empty => continuation(context, position),
            Node::Char(expected) => {
                if let Some(&actual) = context.input.get(position)
                    && self.char_matches(*expected, actual)
                {
                    return continuation(context, position + 1);
                }
                false
            }
            Node::Any => {
                if let Some(&actual) = context.input.get(position)
                    && (self.flags.dot_all || !is_line_terminator(actual))
                {
                    return continuation(context, position + 1);
                }
                false
            }
            Node::Class(class) => {
                if let Some(&actual) = context.input.get(position)
                    && class.matches(actual, self.flags.ignore_case)
                {
                    return continuation(context, position + 1);
                }
                false
            }
            Node::Start => {
                let matched = if self.flags.multiline {
                    position == 0 || is_line_terminator(context.input[position - 1])
                } else {
                    position == 0
                };
                matched && continuation(context, position)
            }
            Node::End => {
                let matched = if self.flags.multiline {
                    position == context.input.len() || is_line_terminator(context.input[position])
                } else {
                    position == context.input.len()
                };
                matched && continuation(context, position)
            }
            Node::WordBoundary(invert) => {
                let before = position > 0 && is_word_character(context.input[position - 1]);
                let after =
                    position < context.input.len() && is_word_character(context.input[position]);
                let boundary = before != after;
                (boundary != *invert) && continuation(context, position)
            }
            Node::BackRef(index) => {
                self.match_backreference(*index, context, position, continuation)
            }
            Node::Lookahead { positive, body } => {
                let snapshot = context.captures.clone();
                // The assertion is atomic: once the body matches, later
                // backtracking cannot choose a different body path.
                let matched_body = self.match_node(body, context, position, &mut |_, _| true);
                if context.limit_hit.is_some() {
                    context.captures = snapshot;
                    return false;
                }
                if *positive {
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
                    // A failed body may have left captures from partial
                    // alternatives; a negative assertion must not expose them.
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
            Node::Group { index, body } => {
                self.match_group(*index, body, context, position, continuation)
            }
            Node::Alt(alternatives) => {
                for alternative in alternatives {
                    let snapshot = context.captures.clone();
                    if self.match_node(alternative, context, position, continuation) {
                        return true;
                    }
                    context.captures = snapshot;
                }
                false
            }
            Node::Concat(nodes) => self.match_sequence(nodes, context, position, continuation),
            Node::Repeat(repeat) => self.match_repeat(repeat, context, position, continuation),
        }
    }

    fn match_sequence(
        &self,
        nodes: &[Node],
        context: &mut Context<'_>,
        position: usize,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if !context.enter() {
            return false;
        }
        if !context.step() {
            context.leave();
            return false;
        }
        let result = if let Some((first, rest)) = nodes.split_first() {
            self.match_node(first, context, position, &mut |context, next| {
                self.match_sequence(rest, context, next, continuation)
            })
        } else {
            continuation(context, position)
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
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let snapshot = context.captures.clone();
        let mut inner = |context: &mut Context<'_>, end: usize| {
            let previous = context.captures[index];
            context.captures[index] = Some((position, end));
            if continuation(context, end) {
                return true;
            }
            context.captures[index] = previous;
            false
        };
        let matched = self.match_node(body, context, position, &mut inner);
        if !matched {
            context.captures = snapshot;
        }
        matched
    }

    fn match_backreference(
        &self,
        index: usize,
        context: &mut Context<'_>,
        position: usize,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let Some(Some((begin, end))) = context.captures.get(index).copied() else {
            return continuation(context, position);
        };
        let length = end - begin;
        if length == 0 {
            return continuation(context, position);
        }
        if position + length > context.input.len() {
            return false;
        }

        for offset in 0..length {
            let expected = context.input[begin + offset];
            let actual = context.input[position + offset];
            let equal = if self.flags.ignore_case {
                canonically_equivalent(expected, actual)
            } else {
                expected == actual
            };
            if !equal {
                return false;
            }
        }

        continuation(context, position + length)
    }

    fn match_repeat(
        &self,
        repeat: &RepeatSpec,
        context: &mut Context<'_>,
        position: usize,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let snapshot = context.captures.clone();
        let matched = if let Some(single) =
            self.match_single(&repeat.body, context, position, continuation, repeat)
        {
            single
        } else {
            self.repeat_step(repeat, context, position, 0, continuation)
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
        if !matches!(body, Node::Char(_) | Node::Any | Node::Class(_)) {
            return None;
        }

        let mut count = 0usize;
        let mut end = position;
        while count < repeat.max && end < context.input.len() {
            if !context.step() {
                return Some(false);
            }
            let matches = match body {
                Node::Char(expected) => self.char_matches(*expected, context.input[end]),
                Node::Any => self.flags.dot_all || !is_line_terminator(context.input[end]),
                Node::Class(class) => class.matches(context.input[end], self.flags.ignore_case),
                _ => unreachable!("checked single-character node"),
            };
            if !matches {
                break;
            }
            end += 1;
            count += 1;
        }

        if repeat.greedy {
            let mut candidate = count;
            loop {
                if candidate >= repeat.min
                    && self.try_single_count(position + candidate, context, continuation)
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
                if self.try_single_count(position + candidate, context, continuation) {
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
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if !context.enter() {
            return false;
        }
        if !context.step() {
            context.leave();
            return false;
        }
        let result = self.repeat_step_inner(repeat, context, position, count, continuation);
        context.leave();
        result
    }

    fn repeat_step_inner(
        &self,
        repeat: &RepeatSpec,
        context: &mut Context<'_>,
        position: usize,
        count: usize,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        if repeat.greedy {
            if count < repeat.max {
                let snapshot = context.captures.clone();
                clear_captures(context, repeat.captures);
                let mut step = |context: &mut Context<'_>, end: usize| {
                    if end == position && count >= repeat.min {
                        return false;
                    }
                    self.repeat_step(repeat, context, end, count + 1, continuation)
                };
                if self.match_node(&repeat.body, context, position, &mut step) {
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
                clear_captures(context, repeat.captures);
                let mut step = |context: &mut Context<'_>, end: usize| {
                    if end == position && count >= repeat.min {
                        return false;
                    }
                    self.repeat_step(repeat, context, end, count + 1, continuation)
                };
                if self.match_node(&repeat.body, context, position, &mut step) {
                    return true;
                }
                context.captures = snapshot;
            }
            false
        }
    }

    fn char_matches(&self, expected: u16, actual: u16) -> bool {
        if self.flags.ignore_case {
            canonically_equivalent(expected, actual)
        } else {
            expected == actual
        }
    }
}

fn clear_captures(context: &mut Context<'_>, span: Option<(usize, usize)>) {
    if let Some((first, last)) = span {
        for slot in &mut context.captures[first..=last] {
            *slot = None;
        }
    }
}

struct Context<'a> {
    input: &'a [u16],
    captures: Vec<CaptureSlot>,
    steps: u64,
    depth: usize,
    limits: Limits,
    limit_hit: Option<MatchError>,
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
        if self.steps >= self.limits.max_steps {
            self.limit_hit = Some(MatchError::StepLimit);
            return false;
        }
        self.steps += 1;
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
    fn unsupported_features_are_rejected() {
        assert!(matches!(
            Regex::new("(?<=a)b", ""),
            Err(CompileError::Unsupported(_))
        ));
        assert!(matches!(
            Regex::new("(?<name>a)", ""),
            Err(CompileError::Unsupported(_))
        ));
        assert!(matches!(
            Regex::new("(?i:a)", ""),
            Err(CompileError::Unsupported(_))
        ));
        assert!(matches!(
            Regex::new("a", "u"),
            Err(CompileError::Unsupported(_))
        ));
        assert!(matches!(
            Regex::new("a", "v"),
            Err(CompileError::Unsupported(_))
        ));
        assert!(matches!(
            Regex::new("\\k<name>", ""),
            Err(CompileError::Unsupported(_))
        ));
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
        ];

        let native = run_native(&cases);

        for (index, case) in cases.iter().enumerate() {
            let pattern = regex(case.pattern, case.flags);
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
