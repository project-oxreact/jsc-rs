// SPDX-License-Identifier: BSD-3-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in the
// repository's LICENSE file. This module adapts the bytecode shape and
// matching loop of WebKit's Yarr interpreter to an iterative, explicitly
// bounded Rust execution engine. The adapted rules remain subject to the
// upstream terms reproduced below.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/yarr/YarrInterpreter.cpp
//   Source/JavaScriptCore/yarr/YarrInterpreter.h
//   Source/JavaScriptCore/yarr/YarrPattern.h
//
// Copyright (C) 2009-2020 Apple Inc. All rights reserved.
// Copyright (C) 2009-2023 Apple Inc. All rights reserved.
// Copyright (C) 2009-2025 Apple Inc. All rights reserved.
// Copyright (C) 2021 Apple Inc. All rights reserved.
// Copyright (C) 2025 Apple Inc. All rights reserved.
// Copyright (C) 2012-2016 Apple Inc. All rights reserved.
// Copyright (C) 2012-2018 Apple Inc. All rights reserved.
// Copyright (C) 2010, 2013-2017 Apple Inc. All rights reserved.
// Copyright (C) 2010 Peter Varga (pvarga@inf.u-szeged.hu), University of Szeged
// Copyright (C) 2020 Alexey Shvayka <shvaikalesh@gmail.com>.
// Copyright (C) 2025 Tetsuharu Ohzeki <tetsuharu.ohzeki@gmail.com>.
// Copyright (C) 2019 Sony Interactive Entertainment Inc.
// Copyright (C) 2017 Yusuke Suzuki <utatane.tea@gmail.com>.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR
// BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY,
// WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE
// OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN
// IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Original work: Copyright (c) 2026, jsc-rs contributors. Licensed under the
// BSD 3-Clause License in `LICENSE`.

//! Opt-in iterative bytecode matcher for [`crate::yarr`].
//!
//! The compiler lowers the existing parsed [`super::Node`] tree into a flat
//! instruction list. Execution uses an explicit backtracking stack, so nested
//! groups and alternatives cannot grow the native stack. Work is charged to the
//! caller's shared step budget and the stack length is bounded by
//! [`super::Limits::max_stack_depth`].
//!
//! Eligibility is deliberately conservative. Supported nodes are literals,
//! `.`, character classes, `^`, `$`, word boundaries, sequences, alternation,
//! capturing groups, capture chains, and finite greedy or lazy quantifiers
//! whose body always consumes at least one code point. Backreferences and
//! bounded assertion subprograms share the search budget. Unicode Sets require
//! the reference matcher's string alternatives and folding rules. They fall
//! back before execution, as do scoped modifiers and unbounded repeats.
//!
//! The engine is disabled by default and has no JIT machine code.

use super::{
    CaptureSlot, CharacterClass, Direction, Input, Limits, Match, MatchError, Node,
    Program as AstProgram, QUANTIFY_INFINITE, canonicalize_with, capture_span, code_point_at,
    code_point_before, is_line_terminator, is_word_character, min_width,
};

/// Maximum number of unrolled quantifier copies before falling back.
const MAX_REPEAT_COPIES: usize = 256;

/// Maximum nested lookaround depth compiled into assertion subprograms.
const MAX_ASSERTION_DEPTH: usize = 8;

/// Shared limit on instructions and variable payloads across assertion programs.
const MAX_CODE_LEN: usize = 100_000;

#[derive(Clone, Debug)]
pub(super) enum Instr {
    Char(u32),
    Any,
    Class(CharacterClass),
    Start,
    End,
    WordBoundary(bool),
    SaveStart(usize),
    SaveEnd(usize),
    Clear {
        first: usize,
        last: usize,
    },
    Assert {
        program: Box<Program>,
        positive: bool,
        direction: Direction,
    },
    BackRef(Vec<usize>),
    Split {
        preferred: usize,
        alternative: usize,
    },
    Jump(usize),
    Match,
}

/// A compiled bytecode program. It borrows nothing from the pattern.
#[derive(Clone, Debug)]
pub(super) struct Program {
    pub(super) code: Vec<Instr>,
    pub(super) group_count: usize,
    pub(super) flags: super::Flags,
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    pc: usize,
    position: usize,
}

/// Compile `program` into bytecode, or return `None` when the pattern uses a
/// construct the iterative engine does not implement.
pub(super) fn compile(program: &AstProgram) -> Option<Program> {
    if program.flags.unicode_sets {
        return None;
    }
    let mut remaining = MAX_CODE_LEN;
    compile_node(
        &program.body,
        program.group_count,
        program.flags,
        Direction::Forward,
        0,
        &mut remaining,
    )
}

fn compile_node(
    body: &Node,
    group_count: usize,
    flags: super::Flags,
    direction: Direction,
    assertion_depth: usize,
    remaining: &mut usize,
) -> Option<Program> {
    let mut compiler = Compiler {
        code: Vec::new(),
        group_count,
        flags,
        direction,
        assertion_depth,
        remaining,
    };
    compiler.emit(body).ok()?;
    compiler.push(Instr::Match).ok()?;
    Some(Program {
        code: compiler.code,
        group_count,
        flags,
    })
}

struct Compiler<'a> {
    code: Vec<Instr>,
    group_count: usize,
    flags: super::Flags,
    direction: Direction,
    assertion_depth: usize,
    remaining: &'a mut usize,
}

impl Compiler<'_> {
    fn charge(&mut self, amount: usize) -> Result<(), ()> {
        *self.remaining = self.remaining.checked_sub(amount).ok_or(())?;
        Ok(())
    }

    fn push(&mut self, instruction: Instr) -> Result<usize, ()> {
        self.charge(1)?;
        let index = self.code.len();
        self.code.push(instruction);
        Ok(index)
    }

    fn emit(&mut self, node: &Node) -> Result<(), ()> {
        match node {
            Node::Empty => {}
            Node::Char(expected) => {
                self.push(Instr::Char(*expected))?;
            }
            Node::Any => {
                self.push(Instr::Any)?;
            }
            Node::Class(class) => {
                self.charge(class.ranges.len())?;
                self.push(Instr::Class(class.clone()))?;
            }
            Node::Start => {
                self.push(Instr::Start)?;
            }
            Node::End => {
                self.push(Instr::End)?;
            }
            Node::WordBoundary(invert) => {
                self.push(Instr::WordBoundary(*invert))?;
            }
            Node::Group { index, body } => {
                self.push(Instr::SaveStart(*index))?;
                self.emit(body)?;
                self.push(Instr::SaveEnd(*index))?;
            }
            Node::CaptureChain { indices, body } => {
                for &index in indices {
                    self.push(Instr::SaveStart(index))?;
                }
                self.emit(body)?;
                for &index in indices.iter().rev() {
                    self.push(Instr::SaveEnd(index))?;
                }
            }
            Node::Concat(nodes) => match self.direction {
                Direction::Forward => {
                    for node in nodes {
                        self.emit(node)?;
                    }
                }
                Direction::Backward => {
                    for node in nodes.iter().rev() {
                        self.emit(node)?;
                    }
                }
            },
            Node::Alt(alternatives) => self.emit_alternation(alternatives)?,
            Node::Repeat(repeat) => self.emit_repeat(repeat)?,
            Node::Lookahead { positive, body } => {
                self.emit_assertion(*positive, body, Direction::Forward)?
            }
            Node::Lookbehind { positive, body } => {
                self.emit_assertion(*positive, body, Direction::Backward)?
            }
            Node::BackRef(index) => {
                self.push(Instr::BackRef(vec![*index]))?;
            }
            Node::NamedBackRefs(indices) => {
                self.charge(indices.len())?;
                self.push(Instr::BackRef(indices.clone()))?;
            }
            Node::NestedRepeats { .. } | Node::ScopedModifiers { .. } => return Err(()),
            Node::NamedBackReference { .. } => {
                unreachable!("named backreference resolved before matching")
            }
        }
        Ok(())
    }

    fn emit_assertion(
        &mut self,
        positive: bool,
        body: &Node,
        direction: Direction,
    ) -> Result<(), ()> {
        if self.assertion_depth >= MAX_ASSERTION_DEPTH {
            return Err(());
        }
        let program = compile_node(
            body,
            self.group_count,
            self.flags,
            direction,
            self.assertion_depth + 1,
            self.remaining,
        )
        .ok_or(())?;
        self.push(Instr::Assert {
            program: Box::new(program),
            positive,
            direction,
        })?;
        Ok(())
    }

    fn emit_alternation(&mut self, alternatives: &[Node]) -> Result<(), ()> {
        let mut jumps = Vec::new();
        for (index, alternative) in alternatives.iter().enumerate() {
            if index + 1 == alternatives.len() {
                self.emit(alternative)?;
                continue;
            }
            let split = self.push(Instr::Split {
                preferred: 0,
                alternative: 0,
            })?;
            let body = self.code.len();
            self.emit(alternative)?;
            jumps.push(self.push(Instr::Jump(0))?);
            let next = self.code.len();
            self.code[split] = Instr::Split {
                preferred: body,
                alternative: next,
            };
        }
        let end = self.code.len();
        for jump in jumps {
            self.code[jump] = Instr::Jump(end);
        }
        Ok(())
    }

    fn emit_repeat(&mut self, repeat: &super::RepeatSpec) -> Result<(), ()> {
        if repeat.max == QUANTIFY_INFINITE || repeat.max > MAX_REPEAT_COPIES {
            return Err(());
        }
        // Empty bodies would need the reference matcher's empty-iteration
        // guard and capture restoration order, so leave them to that engine.
        if min_width(&repeat.body) == 0 {
            return Err(());
        }
        let span = capture_span(&repeat.body);

        for _ in 0..repeat.min {
            if let Some((first, last)) = span {
                self.push(Instr::Clear { first, last })?;
            }
            self.emit(&repeat.body)?;
        }

        let optional = repeat.max - repeat.min;
        if optional == 0 {
            return Ok(());
        }
        let mut splits = Vec::with_capacity(optional);
        let mut bodies = Vec::with_capacity(optional);
        for _ in 0..optional {
            let split = self.push(Instr::Split {
                preferred: 0,
                alternative: 0,
            })?;
            let body = self.code.len();
            splits.push(split);
            bodies.push(body);
            if let Some((first, last)) = span {
                self.push(Instr::Clear { first, last })?;
            }
            self.emit(&repeat.body)?;
        }
        let end = self.code.len();
        for (split, body) in splits.into_iter().zip(bodies) {
            self.code[split] = if repeat.greedy {
                Instr::Split {
                    preferred: body,
                    alternative: end,
                }
            } else {
                Instr::Split {
                    preferred: end,
                    alternative: body,
                }
            };
        }
        Ok(())
    }
}

impl Program {
    /// Run one match attempt starting at `start`, charging `steps` and pushing
    /// at most `limits.max_stack_depth` backtracking frames.
    pub(super) fn match_at(
        &self,
        input: &[u16],
        start: usize,
        steps: &mut u64,
        limits: Limits,
    ) -> Result<Option<Match>, MatchError> {
        let captures = vec![None; self.group_count + 1];
        let Some((end, mut captures)) =
            self.run(input, start, steps, limits, Direction::Forward, captures)?
        else {
            return Ok(None);
        };
        captures[0] = Some((start, end));
        Ok(Some(Match {
            start,
            end,
            captures,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        input: &[u16],
        start: usize,
        steps: &mut u64,
        limits: Limits,
        direction: Direction,
        mut captures: Vec<CaptureSlot>,
    ) -> Result<Option<(usize, Vec<CaptureSlot>)>, MatchError> {
        let mut stack: Vec<(Frame, Vec<CaptureSlot>)> = Vec::new();
        let mut pc = 0usize;
        let mut position = start;

        loop {
            if pc >= self.code.len() {
                return Ok(None);
            }
            let mut charge = 1u64;
            let mut failed = false;
            match &self.code[pc] {
                Instr::Char(expected) => {
                    let decoded = match direction {
                        Direction::Forward => {
                            code_point_at(Input::Flat(input), position, self.flags.unicode)
                        }
                        Direction::Backward => {
                            code_point_before(Input::Flat(input), position, self.flags.unicode)
                        }
                    };
                    if let Some((actual, next)) = decoded {
                        let equal = if self.flags.ignore_case {
                            canonicalize_with(*expected, self.flags.unicode)
                                == canonicalize_with(actual, self.flags.unicode)
                        } else {
                            *expected == actual
                        };
                        if equal {
                            position = match direction {
                                Direction::Forward => position + next,
                                Direction::Backward => next,
                            };
                            pc += 1;
                        } else {
                            failed = true;
                        }
                    } else {
                        failed = true;
                    }
                }
                Instr::Any => {
                    let decoded = match direction {
                        Direction::Forward => {
                            code_point_at(Input::Flat(input), position, self.flags.unicode)
                        }
                        Direction::Backward => {
                            code_point_before(Input::Flat(input), position, self.flags.unicode)
                        }
                    };
                    if let Some((actual, next)) = decoded {
                        if self.flags.dot_all || !is_line_terminator(actual) {
                            position = match direction {
                                Direction::Forward => position + next,
                                Direction::Backward => next,
                            };
                            pc += 1;
                        } else {
                            failed = true;
                        }
                    } else {
                        failed = true;
                    }
                }
                Instr::Class(class) => {
                    let decoded = match direction {
                        Direction::Forward => {
                            code_point_at(Input::Flat(input), position, self.flags.unicode)
                        }
                        Direction::Backward => {
                            code_point_before(Input::Flat(input), position, self.flags.unicode)
                        }
                    };
                    if let Some((actual, next)) = decoded {
                        if class.matches(actual, self.flags.ignore_case, self.flags) {
                            position = match direction {
                                Direction::Forward => position + next,
                                Direction::Backward => next,
                            };
                            pc += 1;
                        } else {
                            failed = true;
                        }
                    } else {
                        failed = true;
                    }
                }
                Instr::Start => {
                    let matched = if self.flags.multiline {
                        position == 0 || is_line_terminator(u32::from(input[position - 1]))
                    } else {
                        position == 0
                    };
                    if matched {
                        pc += 1;
                    } else {
                        failed = true;
                    }
                }
                Instr::End => {
                    let matched = if self.flags.multiline {
                        position == input.len() || is_line_terminator(u32::from(input[position]))
                    } else {
                        position == input.len()
                    };
                    if matched {
                        pc += 1;
                    } else {
                        failed = true;
                    }
                }
                Instr::WordBoundary(invert) => {
                    let word = |unit: u16| {
                        let ch = u32::from(unit);
                        is_word_character(if self.flags.unicode && self.flags.ignore_case {
                            super::sets::fold(ch)
                        } else {
                            ch
                        })
                    };
                    let before = position > 0 && word(input[position - 1]);
                    let after = position < input.len() && word(input[position]);
                    if (before != after) != *invert {
                        pc += 1;
                    } else {
                        failed = true;
                    }
                }
                Instr::SaveStart(index) => {
                    captures[*index] = Some((position, position));
                    pc += 1;
                }
                Instr::SaveEnd(index) => {
                    captures[*index] = Some(match (direction, captures[*index]) {
                        (Direction::Forward, Some((begin, _))) => (begin, position),
                        (Direction::Backward, Some((begin, _))) => (position, begin),
                        (_, None) => (position, position),
                    });
                    pc += 1;
                }
                Instr::Clear { first, last } => {
                    charge += (last - first + 1) as u64;
                    for slot in &mut captures[*first..=*last] {
                        *slot = None;
                    }
                    pc += 1;
                }
                Instr::Assert {
                    program,
                    positive,
                    direction: assertion_direction,
                } => {
                    let mut nested = limits;
                    nested.max_stack_depth = limits
                        .max_stack_depth
                        .checked_sub(stack.len() + 1)
                        .ok_or(MatchError::StackLimit)?;
                    if !charge_steps(steps, limits, captures.len() as u64) {
                        return Err(MatchError::StepLimit);
                    }
                    let result = program.run(
                        input,
                        position,
                        steps,
                        nested,
                        *assertion_direction,
                        captures.clone(),
                    )?;
                    match (positive, result) {
                        (true, Some((_, sub_captures))) => captures = sub_captures,
                        (true, None) | (false, Some(_)) => failed = true,
                        (false, None) => {}
                    }
                    if !failed {
                        pc += 1;
                    }
                }
                Instr::BackRef(indices) => {
                    if !charge_steps(steps, limits, indices.len() as u64) {
                        return Err(MatchError::StepLimit);
                    }
                    let index = indices
                        .iter()
                        .copied()
                        .find(|&index| captures.get(index).copied().flatten().is_some());
                    let Some(index) = index else {
                        if !charge_steps(steps, limits, charge) {
                            return Err(MatchError::StepLimit);
                        }
                        pc += 1;
                        continue;
                    };
                    let (begin, end) = captures[index].expect("participating capture");
                    let length = end - begin;
                    if length == 0 {
                        pc += 1;
                    } else {
                        let input_start = match direction {
                            Direction::Forward => Some(position),
                            Direction::Backward => position.checked_sub(length),
                        };
                        let next = match input_start {
                            Some(input_start) => {
                                match backreference_end(
                                    input,
                                    begin,
                                    end,
                                    input_start,
                                    self.flags.unicode,
                                    self.flags.ignore_case,
                                    steps,
                                    limits,
                                )? {
                                    Some(input_end) if input_end == input_start + length => {
                                        Some(match direction {
                                            Direction::Forward => input_end,
                                            Direction::Backward => input_start,
                                        })
                                    }
                                    _ => None,
                                }
                            }
                            None => None,
                        };
                        if let Some(next) = next {
                            position = next;
                            pc += 1;
                        } else {
                            failed = true;
                        }
                    }
                }
                Instr::Split {
                    preferred,
                    alternative,
                } => {
                    if stack.len() >= limits.max_stack_depth {
                        return Err(MatchError::StackLimit);
                    }
                    if !charge_steps(steps, limits, captures.len() as u64) {
                        return Err(MatchError::StepLimit);
                    }
                    stack.push((
                        Frame {
                            pc: *alternative,
                            position,
                        },
                        captures.clone(),
                    ));
                    pc = *preferred;
                }
                Instr::Jump(target) => {
                    pc = *target;
                }
                Instr::Match => {
                    if !charge_steps(steps, limits, charge) {
                        return Err(MatchError::StepLimit);
                    }
                    return Ok(Some((position, captures)));
                }
            }

            if !charge_steps(steps, limits, charge) {
                return Err(MatchError::StepLimit);
            }

            if failed {
                let Some((frame, saved)) = stack.pop() else {
                    return Ok(None);
                };
                pc = frame.pc;
                position = frame.position;
                captures = saved;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn backreference_end(
    input: &[u16],
    begin: usize,
    end: usize,
    input_start: usize,
    unicode: bool,
    ignore_case: bool,
    steps: &mut u64,
    limits: Limits,
) -> Result<Option<usize>, MatchError> {
    let length = end - begin;
    if input_start + length > input.len() {
        return Ok(None);
    }
    if unicode {
        let mut capture_position = begin;
        let mut input_position = input_start;
        while capture_position < end {
            if !charge_steps(steps, limits, 1) {
                return Err(MatchError::StepLimit);
            }
            let Some((expected, expected_width)) =
                code_point_at(Input::Flat(input), capture_position, true)
            else {
                return Ok(None);
            };
            let Some((actual, actual_width)) =
                code_point_at(Input::Flat(input), input_position, true)
            else {
                return Ok(None);
            };
            let equal = if ignore_case {
                canonicalize_with(expected, true) == canonicalize_with(actual, true)
            } else {
                expected == actual
            };
            if !equal {
                return Ok(None);
            }
            capture_position += expected_width;
            input_position += actual_width;
        }
        return Ok(Some(input_position));
    }

    for offset in 0..length {
        if !charge_steps(steps, limits, 1) {
            return Err(MatchError::StepLimit);
        }
        let expected = input[begin + offset];
        let actual = input[input_start + offset];
        let equal = if ignore_case {
            canonicalize_with(u32::from(expected), false)
                == canonicalize_with(u32::from(actual), false)
        } else {
            expected == actual
        };
        if !equal {
            return Ok(None);
        }
    }
    Ok(Some(input_start + length))
}

fn charge_steps(steps: &mut u64, limits: Limits, amount: u64) -> bool {
    if limits.max_steps.saturating_sub(*steps) < amount {
        return false;
    }
    *steps += amount;
    true
}

#[cfg(test)]
mod tests {
    use super::super::{Flags, Limits, MatchError, Regex};

    fn reference(pattern: &str, flags: &str) -> Regex {
        Regex::new(pattern, flags).expect("pattern compiles")
    }

    fn bytecode(pattern: &str, flags: &str) -> Regex {
        let mut regex = reference(pattern, flags);
        regex.set_bytecode_enabled(true);
        regex
    }

    fn compare(pattern: &str, flags: &str, inputs: &[&str], eligible: bool) {
        let reference = reference(pattern, flags);
        let compiled = bytecode(pattern, flags);
        assert_eq!(compiled.bytecode_ready(), eligible, "{pattern}");
        for input in inputs {
            let units: Vec<u16> = input.encode_utf16().collect();
            for start in 0..=units.len() {
                let expected = reference.exec_from(&units, start);
                let actual = compiled.exec_from(&units, start);
                assert_eq!(
                    actual, expected,
                    "pattern {pattern:?} flags {flags:?} input {input:?} start {start}"
                );
            }
        }
    }

    #[test]
    fn bytecode_is_opt_in() {
        let mut regex = reference("abc", "");
        assert!(!regex.bytecode_ready());
        regex.set_bytecode_enabled(true);
        assert!(regex.bytecode_ready());
        regex.set_bytecode_enabled(false);
        assert!(!regex.bytecode_ready());
    }

    #[test]
    fn bytecode_and_unicode_sets_fallback_match_the_reference_engine() {
        let corpus: &[(&str, &str, &[&str])] = &[
            ("abc", "", &["abc", "xabcx", "ab", ""]),
            ("", "", &["", "a"]),
            ("()", "", &["", "a"]),
            ("(a)|(b)", "", &["a", "b", "c"]),
            ("abc", "i", &["ABC", "xAbCx", "abd"]),
            ("[a-c]{1,2}", "i", &["A", "aBc", "d"]),
            (".", "s", &["\n", "a"]),
            ("a|bc", "", &["a", "bc", "c", "abc"]),
            ("(a)(b)?", "", &["a", "ab", "b", "aab"]),
            (
                "(?:ab|a){0,2}",
                "",
                &["", "a", "ab", "aba", "abab", "ababab"],
            ),
            ("a{2,4}", "", &["a", "aa", "aaa", "aaaa", "aaaaa"]),
            ("a{2,4}?", "", &["a", "aa", "aaa", "aaaa", "aaaaa"]),
            ("(a|b){2}", "", &["ab", "ba", "aa", "aba"]),
            ("a?b", "", &["b", "ab", "aab", "a"]),
            ("[a-c]{1,3}", "", &["a", "abc", "abcd", "d"]),
            (".", "", &["a", "\n", "😀"]),
            ("^a$", "", &["a", "a\n", "ba"]),
            ("^a$", "m", &["a", "x\na\ny", "b"]),
            ("\\bword\\b", "", &["word", "a word b", "wordy"]),
            ("((a))", "", &["a", "b", "aa"]),
            ("(?<x>a)(?<y>b)?", "", &["a", "ab", "b"]),
            ("(?<x>a)|(?<x>b)", "", &["a", "b", "c"]),
            ("😀x", "u", &["😀x", "a😀x", "😀"]),
            ("[a-c😀]{1,2}", "u", &["a😀", "😀", "d"]),
            ("[\\q{ab}c]", "v", &["ab", "c", "a", "abc"]),
            ("[\\q{ab|cd}]", "v", &["ab", "cd", "abc"]),
            ("[[a-z]&&[^aeiou]]{1,2}", "v", &["bcdf", "ae", "b"]),
            ("[a--b]", "v", &["a", "b", "c"]),
            ("(?<x>a)|(?<x>[\\q{bc}])", "v", &["a", "bc", "b"]),
            ("a{0,3}?", "", &["", "a", "aa", "aaa", "aaaa"]),
            ("(?=a)a", "", &["a", "b"]),
            ("(?!a)b", "", &["b", "a"]),
            ("(?<=a)b", "", &["ab", "b"]),
            ("(?<!a)b", "", &["b", "ab"]),
            ("(?=(a))a", "", &["a"]),
            ("(a)(?=(b))", "", &["ab"]),
            ("(?<=((a)(b)))c", "", &["abc", "xabc"]),
            ("(?<=(a{1,3}))b", "", &["aaab", "ab"]),
            ("(?<=(a)\\1)b", "", &["aab", "ab"]),
            ("(?<=(?<x>[\\q{ab}]))\\k<x>", "v", &["abab", "ab"]),
            ("(a)\\1", "", &["aa", "ab"]),
            ("(?<a>a)\\k<a>", "", &["aa", "ab"]),
            ("(?:(?<x>a)|(?<x>b))\\k<x>", "", &["aa", "bb", "ab"]),
            ("(?=(?=(a)))a", "", &["a"]),
            ("(?<=(?=a)a)b", "", &["ab", "b"]),
            ("(?:(?<=(a))b(\\1)){2}", "", &["abaaba"]),
            ("(?!(a){2}).", "", &["ab", "aa"]),
            ("(?=(a)\\1)a", "", &["aa", "ab"]),
            ("(?<=(?<x>a)\\k<x>)b", "", &["aab", "ab"]),
            ("(?<!(a)\\1)b", "", &["aab", "xb"]),
            ("(?<=(?<=a)b)c", "", &["abc", "xbc"]),
            ("(?<=(?:(a){1,2}))c", "", &["aac", "ac"]),
            ("(?<=(a|b))c", "", &["ac", "bc", "c"]),
            ("(?<=(ab|b))c", "", &["abc", "bc"]),
            ("(?<=(a|b)\\1)c", "", &["aac", "bbc", "abc"]),
            ("(a)\\1", "i", &["aA", "aa", "ab"]),
            ("(😀)\\1", "u", &["😀😀", "😀x"]),
            ("(?<x>é)\\k<x>", "i", &["éÉ", "éé"]),
            ("(?<=(a)\\1)b", "i", &["aAb", "aab", "ab"]),
            ("(?<x>[\\q{ab}])\\k<x>", "iv", &["abAB", "abab", "ab"]),
        ];
        for &(pattern, flags, inputs) in corpus {
            compare(pattern, flags, inputs, !flags.contains('v'));
        }
    }

    #[test]
    fn unsupported_patterns_fall_back_safely() {
        let corpus: &[(&str, &str, &[&str])] = &[
            ("a*", "", &["", "aaa"]),
            ("a+", "", &["", "aaa"]),
            ("a{0,}", "", &["", "aaa"]),
            ("a{0,1000}", "", &["", "aaa"]),
            ("(?i:a)b", "", &["ab", "Ab"]),
            ("(a?)*", "", &["", "a"]),
            ("((a)*)*", "", &["", "a"]),
            ("(?<=a*)b", "", &["aaab", "b"]),
            ("(?<=((a){1,2}))c", "", &["aac", "ac"]),
            ("(?=(?=(?=(?=(?=(?=(?=(?=(?=(a))))))))))a", "", &["a"]),
        ];
        for &(pattern, flags, inputs) in corpus {
            compare(pattern, flags, inputs, false);
        }
    }

    #[test]
    fn bytecode_work_is_deterministic_and_bounded() {
        let cases: &[(&str, &str, &str)] = &[
            ("(?:ab|a){0,2}", "", "abab"),
            ("(a|b){2}", "", "ab"),
            ("[a-c]{1,3}", "", "abc"),
            ("[\\q{ab}c]", "v", "ab"),
            ("(?=(a))a", "", "a"),
            ("(?<=(a)\\1)b", "", "aab"),
            ("(?:(?<x>a)|(?<x>b))\\k<x>", "", "bb"),
        ];
        for &(pattern, flags, input) in cases {
            let compiled = bytecode(pattern, flags);
            let units: Vec<u16> = input.encode_utf16().collect();
            let (matched, steps) = compiled.steps_for(&units, 0).expect("bytecode search");
            assert!(matched.is_some(), "{pattern}");
            let (_, again) = compiled.steps_for(&units, 0).expect("repeat search");
            assert_eq!(again, steps, "{pattern} repeat steps");

            let mut limited = compiled.clone();
            limited.set_limits(Limits {
                max_steps: steps,
                max_stack_depth: Limits::default().max_stack_depth,
            });
            assert!(
                limited
                    .exec_from(&units, 0)
                    .expect("exact budget")
                    .is_some()
            );
            limited.set_limits(Limits {
                max_steps: steps - 1,
                max_stack_depth: Limits::default().max_stack_depth,
            });
            assert_eq!(
                limited.exec_from(&units, 0),
                Err(MatchError::StepLimit),
                "{pattern} one step short"
            );
        }
    }

    #[test]
    fn bytecode_reports_stack_and_step_exhaustion() {
        let mut stack_limited = bytecode("a|b", "");
        stack_limited.set_limits(Limits {
            max_steps: 10_000,
            max_stack_depth: 0,
        });
        assert_eq!(
            stack_limited.exec_from(&utf16("b"), 0),
            Err(MatchError::StackLimit)
        );

        let mut step_limited = bytecode("(?:ab|a){0,2}", "");
        step_limited.set_limits(Limits {
            max_steps: 1,
            max_stack_depth: 64,
        });
        assert_eq!(
            step_limited.exec_from(&utf16("ab"), 0),
            Err(MatchError::StepLimit)
        );
        assert_eq!(
            step_limited.exec_from(&utf16("ab"), 0),
            Err(MatchError::StepLimit)
        );
    }

    #[test]
    fn lone_surrogate_inputs_match_the_reference_engine() {
        let pattern: Vec<u16> = ".".encode_utf16().collect();
        let reference = Regex::new_utf16(&pattern, Flags::parse("u").unwrap()).unwrap();
        let mut compiled = reference.clone();
        compiled.set_bytecode_enabled(true);
        assert!(compiled.bytecode_ready());
        for input in [vec![0xd800], vec![0xdc00], vec![0xd800, 0xdc00]] {
            assert_eq!(
                compiled.exec_from(&input, 0),
                reference.exec_from(&input, 0)
            );
        }
    }

    #[test]
    fn assertion_subprograms_share_limits() {
        let mut re = bytecode("(?=a|b)c|a", "");
        assert!(re.bytecode_ready());
        re.set_limits(Limits {
            max_stack_depth: 2,
            ..Limits::default()
        });
        assert_eq!(re.find_str("a"), Err(MatchError::StackLimit));
        let expanded = bytecode("(?:(?=a{256}b{256})a){256}", "");
        assert!(!expanded.bytecode_ready());
    }

    #[test]
    fn oversized_bytecode_programs_fall_back() {
        let pattern = "a{256}".repeat(400);
        let reference = Regex::new(&pattern, "").expect("reference compiles");
        let mut compiled = reference.clone();
        compiled.set_bytecode_enabled(true);
        assert!(!compiled.bytecode_ready());
        let input = utf16("a");
        assert_eq!(
            compiled.exec_from(&input, 0),
            reference.exec_from(&input, 0)
        );
    }

    #[test]
    fn exhaustion_kinds_match_the_reference_engine() {
        let mut reference_steps = reference("abc", "");
        let mut compiled_steps = bytecode("abc", "");
        let step_limits = Limits {
            max_steps: 1,
            max_stack_depth: 64,
        };
        reference_steps.set_limits(step_limits);
        compiled_steps.set_limits(step_limits);
        let units = utf16("abc");
        assert_eq!(
            reference_steps.exec_from(&units, 0),
            Err(MatchError::StepLimit)
        );
        assert_eq!(
            compiled_steps.exec_from(&units, 0),
            Err(MatchError::StepLimit)
        );

        let mut reference_stack = reference("a|b", "");
        let mut compiled_stack = bytecode("a|b", "");
        let stack_limits = Limits {
            max_steps: 10_000,
            max_stack_depth: 0,
        };
        reference_stack.set_limits(stack_limits);
        compiled_stack.set_limits(stack_limits);
        let units = utf16("b");
        assert_eq!(
            reference_stack.exec_from(&units, 0),
            Err(MatchError::StackLimit)
        );
        assert_eq!(
            compiled_stack.exec_from(&units, 0),
            Err(MatchError::StackLimit)
        );
    }

    #[test]
    fn malformed_patterns_still_fail_compilation() {
        for (pattern, flags) in [
            ("(", ""),
            ("[z-a]", ""),
            ("[a-]", "v"),
            ("(?<a>x)(?<a>y)", ""),
            (r"\k<missing>", "u"),
        ] {
            assert!(
                Regex::new(pattern, flags).is_err(),
                "{pattern} /{flags} should not compile"
            );
        }
    }

    #[test]
    fn randomized_bytecode_equivalence() {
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
            const ATOMS: &[&str] = &["a", "b", "[ab]", ".", "(?:ab)"];
            ATOMS[rng.below(ATOMS.len())]
        }

        fn expression(rng: &mut Rng, depth: usize) -> String {
            if depth == 0 {
                return primitive(rng).to_owned();
            }
            let inner = |rng: &mut Rng| expression(rng, depth - 1);
            match rng.below(11) {
                0 => format!("{}|{}", inner(rng), inner(rng)),
                1 => format!("{}{}", inner(rng), inner(rng)),
                2 => format!(
                    "(?:{}){}",
                    inner(rng),
                    ["?", "{0,2}", "{1,2}"][rng.below(3)]
                ),
                3 => format!("({})", inner(rng)),
                4 => format!("(?={}){}", primitive(rng), primitive(rng)),
                5 => format!("(?!{}){}", primitive(rng), primitive(rng)),
                6 => format!("(?<={}){}", primitive(rng), primitive(rng)),
                7 => "(a)\\1".to_owned(),
                8 => "(?<x>a)\\k<x>".to_owned(),
                9 => format!("(?<!{}){}", primitive(rng), primitive(rng)),
                _ => primitive(rng).to_owned(),
            }
        }

        const FLAGS: &[&str] = &["", "i", "m", "u", "v"];
        const CHARS: &[&str] = &["a", "b", "c", "\n"];
        let mut rng = Rng(0x5eed_1234_abcd);
        for _ in 0..64 {
            let pattern = expression(&mut rng, 2);
            let flags = FLAGS[rng.below(FLAGS.len())];
            let Ok(reference) = Regex::new(&pattern, flags) else {
                continue;
            };
            let mut compiled = reference.clone();
            compiled.set_bytecode_enabled(true);
            let mut input = String::new();
            for _ in 0..rng.below(6) {
                input.push_str(CHARS[rng.below(CHARS.len())]);
            }
            let units: Vec<u16> = input.encode_utf16().collect();
            for start in 0..=units.len() {
                let expected = reference.exec_from(&units, start);
                let actual = compiled.exec_from(&units, start);
                assert_eq!(
                    actual, expected,
                    "pattern {pattern:?} flags {flags:?} input {input:?} start {start}"
                );
            }
        }
    }

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }
}
