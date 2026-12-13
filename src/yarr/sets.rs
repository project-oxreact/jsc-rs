// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust is BSD-3-Clause. Grammar adapted from WebKit
// Source/JavaScriptCore/yarr/YarrParser.h at the revision in ../yarr.rs.
/*
 * Copyright (C) 2009-2020 Apple Inc. All rights reserved.
 * Copyright (C) 2020 Alexey Shvayka <shvaikalesh@gmail.com>.
 * Copyright (C) 2025 Tetsuharu Ohzeki <tetsuharu.ohzeki@gmail.com>.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Iterative ClassSetExpression parser. Keep the input position on Parser
//! so escapes, Unicode scalar decoding and inline modifiers stay shared.

use super::*;
use CompileError::{InvalidClassSetCharacter as BadChar, InvalidClassSetOperation as BadOp};
use std::collections::BTreeSet;

type Range = (u32, u32);
type Result<T> = std::result::Result<T, CompileError>;

// Bound cumulative table expansion and merge work, including intermediate
// sets subsequently discarded by an intersection or subtraction.
const MAX_SET_WORK: usize = 1 << 22;

pub(super) fn fold(ch: u32) -> u32 {
    fold::SIMPLE
        .binary_search_by_key(&ch, |&(from, _)| from)
        .map_or(ch, |i| fold::SIMPLE[i].1)
}

#[derive(Default)]
pub(super) struct Set {
    ranges: Vec<Range>,
    words: BTreeSet<Vec<u32>>,
    // Static MayContainStrings follows the grammar even when the actual
    // intersection is empty. One-code-point words live in ranges.
    may_strings: bool,
    word_units: usize,
}

impl Set {
    fn add_member(&mut self, member: Vec<u32>) {
        if let [c] = member.as_slice() {
            self.ranges.push((*c, *c));
        } else {
            self.may_strings = true;
            self.word_units += member.len() + 1;
            self.words.insert(member);
        }
    }

    pub(super) fn into_node(self, ignore_case: bool) -> Node {
        Node::Class(CharacterClass {
            ranges: self.ranges,
            strings: Strings::new(self.words, ignore_case),
            negated: false,
        })
    }

    fn negate(&mut self) {
        self.ranges = complement_ranges(&self.ranges);
    }

    fn merge(&mut self, mut other: Set, op: Operation) {
        if op == Operation::Union {
            self.ranges.append(&mut other.ranges);
            self.may_strings |= other.may_strings;
            self.word_units += other.word_units;
            // Extend the larger tree in place. Rebuilding the union on
            // every adjacent disjunction would be quadratic.
            if self.words.len() < other.words.len() {
                std::mem::swap(&mut self.words, &mut other.words);
            }
            self.words.extend(other.words);
            return;
        }
        if op == Operation::Subtract {
            other.negate();
            self.words.retain(|s| !other.words.contains(s));
        } else {
            self.may_strings &= other.may_strings;
            self.words.retain(|s| other.words.contains(s));
        }
        let mut output = Vec::new();
        let mut right = other.ranges.into_iter().peekable();
        for &(lo, hi) in &self.ranges {
            while let Some(&(start, end)) = right.peek() {
                if start > hi {
                    break;
                }
                if end >= lo {
                    output.push((lo.max(start), hi.min(end)));
                }
                if end > hi {
                    break;
                }
                right.next();
            }
        }
        self.ranges = output;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Union,
    Intersect,
    Subtract,
}

// A range is a union term, never an operand of && or --.
struct Frame {
    invert: bool,
    result: Option<Set>,
    op: Option<Operation>,
    waiting: bool,
}

impl Frame {
    fn start(invert: bool) -> Self {
        Self {
            invert,
            result: None,
            op: None,
            waiting: false,
        }
    }
    fn operator(&mut self, op: Operation) -> Result<()> {
        if self.waiting || self.result.is_none() || self.op.is_some_and(|prev| prev != op) {
            return Err(BadOp);
        }
        self.op = Some(op);
        self.waiting = true;
        Ok(())
    }
    fn push(&mut self, term: Set, parser: &mut Parser<'_>) -> Result<()> {
        if self.result.is_some() && !self.waiting {
            self.operator(Operation::Union)?;
        }
        if let Some(left) = &mut self.result {
            let op = self.op.ok_or(BadOp)?;
            if op != Operation::Union {
                parser.charge_set(
                    left.ranges.len() + term.ranges.len() + left.word_units + term.word_units,
                )?;
            }
            left.merge(term, op);
        } else {
            self.result = Some(term);
        }
        self.waiting = false;
        Ok(())
    }
    fn finish(self, parser: &mut Parser<'_>) -> Result<Set> {
        if self.waiting {
            return Err(BadChar);
        }
        let mut set = self.result.unwrap_or_default();
        if self.op == Some(Operation::Union) {
            parser.charge_set(set.ranges.len())?;
            set.ranges = normalize_ranges(set.ranges, false, true);
        }
        if self.invert {
            if set.may_strings {
                return Err(CompileError::NegatedClassSetMayContainStrings);
            }
            parser.charge_set(set.ranges.len() + 1)?;
            set.negate();
        }
        Ok(set)
    }
}

impl Parser<'_> {
    fn charge_set(&mut self, work: usize) -> Result<()> {
        self.set_work += work;
        if self.set_work > MAX_SET_WORK {
            Err(CompileError::PatternTooLarge)
        } else {
            Ok(())
        }
    }

    // Every queried code point is folded too. Non-canonical points in
    // these ranges are unreachable. Complement must happen *after* adding
    // the representatives, including for uppercase property escapes.
    fn point_set(&mut self, source: &[Range], invert: bool) -> Result<Set> {
        self.charge_set(source.len() + 1)?;
        let mut ranges = source.to_vec();
        if self.ignore_case {
            for &(lo, hi) in source {
                let start = fold::SIMPLE.partition_point(|&(from, _)| from < lo);
                for &(from, to) in &fold::SIMPLE[start..] {
                    if from > hi {
                        break;
                    }
                    self.charge_set(1)?;
                    ranges.push((to, to));
                }
            }
            ranges = normalize_ranges(ranges, false, true);
        }
        let mut set = Set {
            ranges,
            ..Set::default()
        };
        if invert {
            set.negate();
        }
        Ok(set)
    }

    pub(super) fn set_escape_start(&self) -> bool {
        self.peek()
            .and_then(|ch| u8::try_from(ch).ok())
            .is_some_and(|ch| b"dDsSwWpP".contains(&ch))
    }

    // Only lone property names may refer to sequences. Test the exact
    // spelling before resolving ordinary binary/category/script properties.
    fn emoji_property(&mut self, inverted: bool) -> Result<Option<Set>> {
        let suffix = &self.pattern[self.index..];
        let Some(end) = suffix.iter().position(|&ch| ch == u16::from(b'}')) else {
            return Ok(None);
        };
        let matches = |name: &str| name.encode_utf16().eq(suffix[..end].iter().copied());
        let all = matches("RGI_Emoji");
        if !all && !emoji::PROPERTIES.iter().any(|p| matches(p.name)) {
            return Ok(None);
        }
        if inverted {
            return Err(CompileError::NegatedClassSetMayContainStrings);
        }
        self.index += end + 1;
        let mut set = if all || matches("Basic_Emoji") {
            self.point_set(emoji::BASIC, false)?
        } else {
            Set::default()
        };
        for property in emoji::PROPERTIES {
            if all || matches(property.name) {
                self.charge_set(property.words.len())?;
                for word in property.words.split(|&c| c == 0).filter(|w| !w.is_empty()) {
                    set.add_member(word.to_vec());
                }
            }
        }
        Ok(Some(set))
    }

    pub(super) fn set_escape(&mut self) -> Result<Set> {
        let code = self.consume() as u8;
        let ranges = match code.to_ascii_lowercase() {
            b'd' => &DIGIT_RANGES[..],
            b's' => &SPACE_RANGES[..],
            b'w' => &WORD_RANGES[..],
            b'p' => {
                if !self.eat(b'{') {
                    return Err(CompileError::InvalidUnicodePropertyExpression);
                }
                if let Some(set) = self.emoji_property(code == b'P')? {
                    return Ok(set);
                }
                match self.parse_unicode_property_expression()? {
                    Resolution::Ranges(ranges) => ranges,
                    Resolution::Invalid => {
                        return Err(CompileError::InvalidUnicodePropertyExpression);
                    }
                }
            }
            _ => return Err(CompileError::InvalidUnicodeEscape),
        };
        self.point_set(ranges, code.is_ascii_uppercase())
    }

    fn set_char(&mut self) -> Result<u32> {
        if self.eat(b'\\') {
            if self.peek() == Some(u16::from(b'q')) {
                return Err(BadChar);
            }
            if self.set_escape_start() {
                return Err(CompileError::InvalidRange);
            }
            if let Some(c) = self.peek().and_then(|c| u8::try_from(c).ok())
                && b"&-!#%,:;<=>@\x60~".contains(&c)
            {
                self.index += 1;
                return Ok(u32::from(c));
            }
            return match self.parse_escape(true)? {
                Escaped::Literal(c) => Ok(c),
                _ => Err(BadChar),
            };
        }
        let unit = self.peek().ok_or(CompileError::CharacterClassUnmatched)?;
        if let Ok(c) = u8::try_from(unit) {
            if c == 0 || b"()[]{}/|-".contains(&c) {
                return Err(BadChar);
            }
            if b"&!#$%*+,.:;<=>?@^\x60~".contains(&c)
                && self.pattern.get(self.index + 1) == Some(&unit)
            {
                return Err(BadOp);
            }
        }
        Ok(self.consume_pattern_code_point())
    }

    fn doubled(&self, byte: u8) -> bool {
        self.pattern[self.index..].starts_with(&[u16::from(byte); 2])
    }

    pub(super) fn parse_set(&mut self) -> Result<Node> {
        self.index += 1;
        let mut frame = Frame::start(self.eat(b'^'));
        let mut parents = Vec::new();
        while self.peek().is_some() {
            if self.eat(b']') {
                let set = frame.finish(self)?;
                let Some(parent) = parents.pop() else {
                    return Ok(set.into_node(self.ignore_case));
                };
                frame = parent;
                if self.peek() == Some(u16::from(b'-')) && !self.doubled(b'-') {
                    return Err(BadOp);
                }
                frame.push(set, self)?;
                continue;
            }
            if self.peek() == Some(u16::from(b'-')) && self.index + 1 == self.pattern.len() {
                return Err(CompileError::CharacterClassUnmatched);
            }
            if self.doubled(b'&') || self.doubled(b'-') {
                let c = self.consume();
                self.index += 1;
                if self.peek().is_none_or(|next| next == c) {
                    return Err(BadChar);
                }
                frame.operator(if c == u16::from(b'&') {
                    Operation::Intersect
                } else {
                    Operation::Subtract
                })?;
                continue;
            }
            if self.eat(b'[') {
                if parents.len() >= MAX_NESTING {
                    return Err(CompileError::PatternTooLarge);
                }
                parents.push(frame);
                frame = Frame::start(self.eat(b'^'));
                continue;
            }
            if self.peek() == Some(u16::from(b'\\')) {
                self.index += 1;
                if self.eat(b'q') {
                    let term = self.string_disjunction()?;
                    if self.peek() == Some(u16::from(b'-')) && !self.doubled(b'-') {
                        return Err(BadOp);
                    }
                    frame.push(term, self)?;
                    continue;
                }
                if self.set_escape_start() {
                    let term = self.set_escape()?;
                    if self.peek() == Some(u16::from(b'-')) && !self.doubled(b'-') {
                        return Err(match self.pattern.get(self.index + 1) {
                            Some(91 | 93) => BadChar,
                            None => CompileError::CharacterClassUnmatched,
                            _ => CompileError::InvalidRange,
                        });
                    }
                    frame.push(term, self)?;
                    continue;
                }
                self.index -= 1;
            }
            let start = self.set_char()?;
            let end = if !self.doubled(b'-') && self.eat(b'-') {
                if matches!(frame.op, Some(Operation::Intersect | Operation::Subtract)) {
                    return Err(BadOp);
                }
                frame.op = Some(Operation::Union);
                let end = self.set_char()?;
                if start > end {
                    return Err(CompileError::CharacterClassRangeOutOfOrder);
                }
                end
            } else {
                start
            };
            let term = self.point_set(&[(start, end)], false)?;
            frame.push(term, self)?;
        }
        Err(CompileError::CharacterClassUnmatched)
    }
}

// Keep strings sorted in both reading directions. Each consumed code point
// narrows a contiguous prefix interval. Only matching endpoints are kept for
// backtracking, so neither string length nor common prefixes grow the stack.
#[derive(Clone, Debug)]
pub(super) struct Strings {
    forward: Vec<Box<[u32]>>,
    backward: Vec<Box<[u32]>>,
    empty: bool,
}

impl Strings {
    fn new(mut words: BTreeSet<Vec<u32>>, ignore_case: bool) -> Option<std::sync::Arc<Self>> {
        if words.is_empty() {
            return None;
        }
        let empty = words.remove(&[][..]);
        // YarrPattern compares multi-character operands by spelling,
        // then applies ignoreCase to the surviving alternatives.
        let mut forward: Vec<_> = words.into_iter().map(Vec::into_boxed_slice).collect();
        if ignore_case {
            for word in &mut forward {
                for c in word.iter_mut() {
                    *c = fold(*c);
                }
            }
            forward.sort_unstable();
            forward.dedup();
        }
        let mut backward: Vec<Box<[u32]>> = forward
            .iter()
            .map(|s| s.iter().rev().copied().collect())
            .collect();
        backward.sort_unstable();
        Some(std::sync::Arc::new(Self {
            forward,
            backward,
            empty,
        }))
    }

    pub(super) fn match_class(
        &self,
        program: &Program,
        class: &CharacterClass,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        let mut choices = Vec::new();
        self.endpoints(program, class, context, position, direction, &mut choices);
        choices
            .into_iter()
            .rev()
            .any(|end| context.step() && continuation(context, end))
    }

    // Push in reverse trial order. Pinned Yarr emits the strings
    // longest-first (including the empty member), then the scalar class.
    fn endpoints(
        &self,
        program: &Program,
        class: &CharacterClass,
        context: &mut Context<'_>,
        position: usize,
        direction: Direction,
        choices: &mut Vec<usize>,
    ) {
        if let Some((c, next)) = program.atom(context.input, position, direction)
            && class.matches(c, context.ignore_case, program.flags)
        {
            choices.push(next);
        }
        if self.empty {
            choices.push(position);
        }
        let mut words = match direction {
            Direction::Forward => self.forward.as_slice(),
            Direction::Backward => self.backward.as_slice(),
        };
        let mut at = position;
        let mut depth = 0;
        while !words.is_empty() {
            if !context.step() {
                return;
            }
            let Some((mut c, next)) = program.atom(context.input, at, direction) else {
                break;
            };
            if context.ignore_case {
                c = fold(c);
            }
            let lo = words.partition_point(|word| word[depth] < c);
            words = &words[lo..];
            let hi = words.partition_point(|word| word[depth] == c);
            words = &words[..hi];
            depth += 1;
            at = next;
            if words.first().is_some_and(|word| word.len() == depth) {
                choices.push(at);
                words = &words[1..];
            }
        }
    }
}

impl Parser<'_> {
    fn string_disjunction(&mut self) -> Result<Set> {
        if !self.eat(b'{') {
            return Err(CompileError::InvalidUnicodeEscape);
        }
        let mut set = Set::default();
        let mut member = Vec::new();
        while self.peek().is_some() {
            let end = self.eat(b'}');
            if end || self.eat(b'|') {
                self.charge_set(member.len() + 1)?;
                if self.ignore_case
                    && let [ch] = member.as_mut_slice()
                {
                    *ch = fold(*ch);
                }
                set.add_member(std::mem::take(&mut member));
                if end {
                    set.ranges = normalize_ranges(set.ranges, false, true);
                    return Ok(set);
                }
            } else {
                // Pinned Yarr treats class escapes in a class string as
                // literal letters. Property escapes remain invalid here.
                if self.peek() == Some(u16::from(b'\\'))
                    && self
                        .pattern
                        .get(self.index + 1)
                        .is_some_and(|&ch| matches!(u8::try_from(ch), Ok(b'q' | b'p' | b'P')))
                {
                    return Err(CompileError::InvalidUnicodeEscape);
                }
                let ch = if self.peek() == Some(u16::from(b'\\'))
                    && self
                        .pattern
                        .get(self.index + 1)
                        .and_then(|&c| u8::try_from(c).ok())
                        .is_some_and(|c| b"dDwWsS".contains(&c))
                {
                    self.index += 1;
                    u32::from(self.consume())
                } else {
                    self.set_char()?
                };
                member.push(ch);
            }
        }
        Err(CompileError::ClassStringDisjunctionUnmatched)
    }
}

// A quantified class can choose different lengths at each position. Keep
// pending alternatives on the heap so a long run of words does not grow
// the native call stack. Class atoms themselves do not write captures.
impl Program {
    pub(super) fn repeat_set(
        &self,
        repeat: &RepeatSpec,
        class: &CharacterClass,
        context: &mut Context<'_>,
        start: usize,
        direction: Direction,
        continuation: &mut dyn FnMut(&mut Context<'_>, usize) -> bool,
    ) -> bool {
        enum Branch {
            More(usize, usize),
            Accept(usize),
        }
        const MAX_BRANCHES: usize = 1 << 18;
        let mut pending = vec![Branch::More(start, 0)];
        let snapshot = context.captures.clone();
        let mut choices = Vec::new();
        while let Some(item) = pending.pop() {
            if context.limit_hit.is_some() || !context.step() {
                return false;
            }
            let (at, count) = match item {
                Branch::Accept(at) => {
                    if continuation(context, at) {
                        return true;
                    }
                    context.captures.clone_from(&snapshot);
                    continue;
                }
                Branch::More(at, count) => (at, count),
            };
            if count >= repeat.min {
                if repeat.greedy {
                    pending.push(Branch::Accept(at))
                } else {
                    if continuation(context, at) {
                        return true;
                    }
                    context.captures.clone_from(&snapshot);
                }
            }
            if count == repeat.max {
                continue;
            }
            choices.clear();
            if let Some(words) = &class.strings {
                words.endpoints(self, class, context, at, direction, &mut choices);
            } else if let Some((ch, end)) = self.atom(context.input, at, direction)
                && class.matches(ch, context.ignore_case, self.flags)
            {
                choices.push(end);
            }
            if pending.len() + choices.len() > MAX_BRANCHES
                || pending.try_reserve(choices.len()).is_err()
            {
                context.limit_hit = Some(MatchError::StackLimit);
                return false;
            }
            for &end in &choices {
                if end != at || count < repeat.min {
                    pending.push(Branch::More(end, count + 1))
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expansion_is_charged_before_discarding_operands() {
        let flags = Flags::parse("v").unwrap();
        for source in [
            r"[\p{L}]",
            r"[\p{RGI_Emoji}]",
            r"[a--\q{ab|bc|cd}]",
            r"[[a-z]&&[0-9]]",
        ] {
            let units: Vec<_> = source.encode_utf16().collect();
            let mut parser = Parser::new(&units, flags, usize::MAX);
            parser.set_work = MAX_SET_WORK - 4;
            assert!(
                matches!(parser.parse_set(), Err(CompileError::PatternTooLarge)),
                "{source}"
            );
        }
    }
}
