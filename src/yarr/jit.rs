// SPDX-License-Identifier: BSD-3-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in the
// repository's LICENSE file. This module adapts the compilation strategy of
// WebKit's Yarr JIT to a pure-Rust planner that emits ARM64 instruction bytes.
// The adapted rules remain subject to the upstream terms reproduced below.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/yarr/YarrJIT.cpp
//   Source/JavaScriptCore/yarr/YarrJIT.h
//   Source/JavaScriptCore/assembler/ARM64Assembler.h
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

//! Pure-Rust ARM64 JIT planning for the bounded Yarr IR.
//!
//! This module turns a bounded [`super::bytecode::Program`] into ARM64
//! instruction bytes, records label relocations, and provides a small decoder
//! and simulator so the generated code can be differentially checked against
//! the reference matcher without creating executable memory, an entry thunk or
//! any `unsafe` code. It is deliberately separate from the Baseline JIT.
//!
//! The planner lowers the bounded IR to a small ARM64 backtracking machine.
//! `Split` emits a choice point on an explicit stack: the continuation address
//! and the current input position are saved, the preferred branch runs first,
//! and a later failure restores the saved position before jumping to the
//! alternative. This handles bounded greedy and lazy quantifiers in the middle
//! of a pattern, alternation with a common suffix, and nested combinations.
//!
//! Eligible patterns contain literals, `.`, simple non-Unicode character
//! classes, non-multiline `^`/`$`, bounded quantifiers, alternation, capturing
//! groups up to a small fixed budget, and positive or negative lookahead whose
//! body is forward, capture-free and itself eligible. Assertion bodies run
//! inline with a saved stack boundary, so their choices cannot escape into the
//! enclosing pattern. Lookbehind, captures inside lookaround, backreferences,
//! unbounded quantifiers, Unicode code-point matching, ignore-case and
//! multiline anchors fall back by returning `None`.
//!
//! The choice stack is bounded by the caller's stack depth. An entry holds a
//! continuation address, an input position and a snapshot of every capture
//! slot, so its size is `16 + 8 * (groups + 1)` bytes. Assertion frames use
//! the same size. Pushing a choice point and every matcher atom consume one
//! shared work unit, so both the instruction stream and the search are
//! explicitly bounded. Work charged before a simulator refusal is reported
//! back to the caller before it falls back.
//!
//! The generated function contract is:
//!
//! ```text
//! x0 = input base (UTF-16 code units)
//! x1 = input length in code units
//! x2 = start position
//! x3 = remaining work units
//! x4 = choice stack base
//! x5 = choice stack capacity in bytes
//! x6 = choice stack pointer
//! x7 = capture base
//! return x0 = end position, -1 no match, -2 work exhausted,
//!            -3 choice stack exhausted
//! ```
//!
//! Each literal, `.`, class atom, capture instruction, assertion frame and
//! choice point consumes one work unit. Bounds checks keep loads inside the
//! input; relocations resolve every branch and `ADR` to a concrete instruction
//! offset.
//!
//! Known omissions are intentional: lookbehind, captures inside an assertion,
//! more than sixteen capture groups, backreferences, word boundaries,
//! unbounded quantifiers, Unicode code-point matching, ignore-case and
//! multiline anchors all fall back before execution. The simulator also stops
//! at a fixed instruction cap and reports a fallback rather than running
//! unboundedly.
//!
use super::{CaptureSlot, Input, PrefilterKind, bytecode, prefilter};

/// Virtual input address used by the simulator. No host pointer is involved.
pub(super) const SIM_INPUT_BASE: u64 = 0x1000_0000;
/// Virtual choice-stack address used by the simulator.
pub(super) const SIM_STACK_BASE: u64 = 0x2000_0000;
/// Virtual capture address used by the simulator.
pub(super) const SIM_CAPTURE_BASE: u64 = 0x3000_0000;
/// Virtual code address used for `ADR` and `BR`.
pub(super) const SIM_CODE_BASE: u64 = 0x4000_0000;

/// Maximum generated instruction words before falling back.
const MAX_JIT_WORDS: usize = 100_000;

/// Maximum number of capture groups this planner models in one plan.
const MAX_CAPTURE_GROUPS: usize = 16;

/// Bytes in one choice-stack entry: continuation address and input position.
const CHOICE_ENTRY_BYTES: u32 = 16;

/// Hard cap on simulated instructions, independent of the work budget.
const MAX_SIM_INSTRUCTIONS: usize = 2_000_000;

/// Result of running a plan in the simulator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Match(usize),
    NoMatch,
    Exhausted,
    StackExhausted,
}

/// Result of searching from a start position with a shared work budget.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum SearchOutcome {
    Match { start: usize, end: usize },
    NoMatch,
    Exhausted,
    StackExhausted,
}

/// Search outcome plus the work units consumed, including prefix scanning.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SearchResult {
    pub(super) outcome: SearchOutcome,
    pub(super) work: u64,
    pub(super) prefilter_work: u64,
    pub(super) prefilter_candidates: u64,
    pub(super) prefilter_exhausted: bool,
    pub(super) captures: Vec<CaptureSlot>,
}

/// Public metadata describing a selected plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PlanSummary {
    pub(super) code_bytes: usize,
    pub(super) relocations: Vec<(usize, usize, u8)>,
    pub(super) prefix: Vec<u16>,
    pub(super) work_per_attempt: u64,
    pub(super) choice_entry_bytes: u32,
    pub(super) anchored_start: bool,
    pub(super) group_count: usize,
    pub(super) prefilter: PrefilterKind,
}

/// A resolved relocation. `offset` and `target` are byte offsets in `code`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Relocation {
    pub(super) offset: usize,
    pub(super) target: usize,
    pub(super) kind: RelocationKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RelocationKind {
    Branch26,
    CondBranch19(u8),
    Adr,
}

impl RelocationKind {
    pub(super) fn code(self) -> u8 {
        match self {
            Self::Branch26 => 0,
            Self::CondBranch19(_) => 1,
            Self::Adr => 2,
        }
    }
}

#[derive(Debug)]
pub(super) enum SimError {
    Decode,
    Memory,
    Pc,
    InstructionLimit,
}

/// One planned ARM64 function and its metadata.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    code: Vec<u8>,
    relocations: Vec<Relocation>,
    prefix: Vec<u16>,
    work_per_attempt: u64,
    entry_bytes: u32,
    anchored_start: bool,
    group_count: usize,
    prefilter: prefilter::Plan,
}

/// One simulated attempt at a single start position.
struct Attempt {
    outcome: Outcome,
    work: u64,
    captures: Vec<CaptureSlot>,
}

impl Plan {
    pub(super) fn summary(&self) -> PlanSummary {
        PlanSummary {
            code_bytes: self.code.len(),
            relocations: self
                .relocations
                .iter()
                .map(|relocation| (relocation.offset, relocation.target, relocation.kind.code()))
                .collect(),
            prefix: self.prefix.clone(),
            work_per_attempt: self.work_per_attempt,
            choice_entry_bytes: self.entry_bytes,
            anchored_start: self.anchored_start,
            group_count: self.group_count,
            prefilter: self.prefilter.kind(),
        }
    }

    #[cfg(test)]
    pub(super) fn code(&self) -> &[u8] {
        &self.code
    }

    #[cfg(test)]
    pub(super) fn relocations(&self) -> &[Relocation] {
        &self.relocations
    }

    #[cfg(test)]
    pub(super) fn prefix(&self) -> &[u16] {
        &self.prefix
    }

    #[cfg(test)]
    pub(super) fn work_per_attempt(&self) -> u64 {
        self.work_per_attempt
    }

    /// Whether the plan has an active start-position prefilter.
    pub(super) fn prefilter_active(&self) -> bool {
        self.prefilter.is_active()
    }

    /// Execute one attempt in the bounded simulator. Used by tests and by
    /// callers that want a single-position probe.
    #[cfg(test)]
    pub(super) fn match_at(
        &self,
        input: &[u16],
        start: usize,
        work_limit: u64,
    ) -> Result<Outcome, SimError> {
        self.match_at_with(input, start, work_limit, 4096)
    }

    #[cfg(test)]
    pub(super) fn match_at_with(
        &self,
        input: &[u16],
        start: usize,
        work_limit: u64,
        stack_frames: usize,
    ) -> Result<Outcome, SimError> {
        if start > input.len() {
            return Ok(Outcome::NoMatch);
        }
        let stack_bytes = stack_frames.saturating_mul(self.entry_bytes as usize);
        simulate(
            &self.code,
            input,
            start,
            work_limit,
            stack_bytes,
            self.group_count,
        )
        .map(|attempt| attempt.outcome)
        .map_err(|(error, _)| error)
    }

    /// Search forward from `start`, sharing one work budget across attempts.
    /// The compiled prefilter skips positions that cannot begin a match; each
    /// skipped position and each candidate attempt is charged.
    pub(super) fn search(
        &self,
        input: &[u16],
        start: usize,
        work_limit: u64,
        stack_frames: usize,
        sticky: bool,
    ) -> Result<SearchResult, (SimError, u64)> {
        if start > input.len() {
            return Ok(SearchResult {
                outcome: SearchOutcome::NoMatch,
                work: 0,
                prefilter_work: 0,
                prefilter_candidates: 0,
                prefilter_exhausted: false,
                captures: Vec::new(),
            });
        }
        if input.len() >= u32::MAX as usize {
            return Err((SimError::Memory, 0));
        }
        let stack_bytes = stack_frames.saturating_mul(self.entry_bytes as usize);
        let mut work = 0u64;
        let mut prefilter_work = 0u64;
        let mut prefilter_candidates = 0u64;
        let mut position = start;
        loop {
            let remaining = work_limit.saturating_sub(work);
            let next =
                self.prefilter
                    .next_candidate(Input::Flat(input), position, remaining, sticky);
            work = work.saturating_add(next.skipped);
            prefilter_work = prefilter_work.saturating_add(next.skipped);
            if next.exhausted {
                return Ok(SearchResult {
                    outcome: SearchOutcome::Exhausted,
                    work,
                    prefilter_work,
                    prefilter_candidates,
                    prefilter_exhausted: true,
                    captures: Vec::new(),
                });
            }
            let Some(candidate) = next.position else {
                return Ok(SearchResult {
                    outcome: SearchOutcome::NoMatch,
                    work,
                    prefilter_work,
                    prefilter_candidates,
                    prefilter_exhausted: false,
                    captures: Vec::new(),
                });
            };
            position = candidate;
            if work >= work_limit {
                return Ok(SearchResult {
                    outcome: SearchOutcome::Exhausted,
                    work,
                    prefilter_work,
                    prefilter_candidates,
                    prefilter_exhausted: false,
                    captures: Vec::new(),
                });
            }
            // The candidate itself is the matcher attempt.
            work += 1;
            prefilter_candidates += 1;
            let attempt = match simulate(
                &self.code,
                input,
                position,
                work_limit.saturating_sub(work),
                stack_bytes,
                self.group_count,
            ) {
                Ok(attempt) => attempt,
                Err((error, used)) => {
                    return Err((error, work.saturating_add(used)));
                }
            };
            work = work.saturating_add(attempt.work);
            match attempt.outcome {
                Outcome::Match(end) => {
                    return Ok(SearchResult {
                        outcome: SearchOutcome::Match {
                            start: position,
                            end,
                        },
                        work,
                        prefilter_work,
                        prefilter_candidates,
                        prefilter_exhausted: false,
                        captures: attempt.captures,
                    });
                }
                Outcome::NoMatch => {}
                Outcome::Exhausted => {
                    return Ok(SearchResult {
                        outcome: SearchOutcome::Exhausted,
                        work,
                        prefilter_work,
                        prefilter_candidates,
                        prefilter_exhausted: false,
                        captures: Vec::new(),
                    });
                }
                Outcome::StackExhausted => {
                    return Ok(SearchResult {
                        outcome: SearchOutcome::StackExhausted,
                        work,
                        prefilter_work,
                        prefilter_candidates,
                        prefilter_exhausted: false,
                        captures: Vec::new(),
                    });
                }
            }
            if sticky || position == input.len() {
                return Ok(SearchResult {
                    outcome: SearchOutcome::NoMatch,
                    work,
                    prefilter_work,
                    prefilter_candidates,
                    prefilter_exhausted: false,
                    captures: Vec::new(),
                });
            }
            position += 1;
        }
    }
}

/// Compile `regex` into an ARM64 plan, or return `None` when the pattern is not
/// eligible or the bounded IR cannot be produced.
pub(super) fn compile(program: &super::Program) -> Option<Plan> {
    let prefilter = program.prefilter.clone();
    let program = bytecode::compile(program)?;
    compile_program(&program, prefilter)
}

/// Static facts gathered before emission.
struct Analysis {
    prefix: Vec<u16>,
    anchored_start: bool,
    work: u64,
}

fn has_captures(code: &[bytecode::Instr]) -> bool {
    code.iter().any(|instruction| {
        matches!(
            instruction,
            bytecode::Instr::SaveStart(_)
                | bytecode::Instr::SaveEnd(_)
                | bytecode::Instr::Clear { .. }
        )
    })
}

/// Validate one instruction stream and return the straight-line work estimate.
/// Assertion bodies are validated recursively; lookbehind and captures inside
/// an assertion are refused because their restoration rules differ.
fn validate_code(code: &[bytecode::Instr]) -> Option<u64> {
    let mut work = 0u64;
    for instruction in code {
        match instruction {
            bytecode::Instr::Char(ch) => {
                if *ch > 0xffff {
                    return None;
                }
                work += 1;
            }
            bytecode::Instr::Any | bytecode::Instr::Class(_) => work += 1,
            bytecode::Instr::Start | bytecode::Instr::End | bytecode::Instr::Match => {}
            bytecode::Instr::Split { .. } | bytecode::Instr::Jump(_) => work += 1,
            bytecode::Instr::SaveStart(_)
            | bytecode::Instr::SaveEnd(_)
            | bytecode::Instr::Clear { .. } => work += 1,
            bytecode::Instr::Assert {
                program,
                positive: _,
                direction,
            } => {
                if !matches!(direction, super::Direction::Forward) {
                    return None;
                }
                if has_captures(&program.code) {
                    return None;
                }
                work += 1;
                work += validate_code(&program.code)?;
            }
            bytecode::Instr::BackRef(_) | bytecode::Instr::WordBoundary(_) => return None,
        }
    }
    Some(work)
}

fn analyze(program: &bytecode::Program) -> Option<Analysis> {
    let work = validate_code(&program.code)?;
    let mut prefix = Vec::new();
    let mut in_prefix = true;
    let anchored_start = matches!(program.code.first(), Some(bytecode::Instr::Start));
    for instruction in &program.code {
        match instruction {
            bytecode::Instr::Char(ch) => {
                if in_prefix {
                    prefix.push(*ch as u16);
                }
            }
            bytecode::Instr::Any | bytecode::Instr::Class(_) => in_prefix = false,
            bytecode::Instr::Start => {
                if !prefix.is_empty() {
                    in_prefix = false;
                }
            }
            bytecode::Instr::End
            | bytecode::Instr::Match
            | bytecode::Instr::Split { .. }
            | bytecode::Instr::Jump(_)
            | bytecode::Instr::SaveStart(_)
            | bytecode::Instr::SaveEnd(_)
            | bytecode::Instr::Clear { .. }
            | bytecode::Instr::Assert { .. } => in_prefix = false,
            bytecode::Instr::BackRef(_) | bytecode::Instr::WordBoundary(_) => return None,
        }
    }
    Some(Analysis {
        prefix,
        anchored_start,
        work,
    })
}

fn compile_program(program: &bytecode::Program, prefilter: prefilter::Plan) -> Option<Plan> {
    if program.flags.unicode || program.flags.ignore_case || program.flags.multiline {
        return None;
    }
    if program.group_count > MAX_CAPTURE_GROUPS {
        return None;
    }
    let match_index = program.code.len().checked_sub(1)?;
    if !matches!(program.code.get(match_index), Some(bytecode::Instr::Match)) {
        return None;
    }
    let analysis = analyze(program)?;
    let entry_bytes = CHOICE_ENTRY_BYTES + ((program.group_count + 1) * 8) as u32;
    let (code, relocations) = emit_program(program)?;
    Some(Plan {
        code,
        relocations,
        prefix: analysis.prefix,
        work_per_attempt: analysis.work,
        entry_bytes,
        anchored_start: analysis.anchored_start,
        group_count: program.group_count,
        prefilter,
    })
}

fn emit_program(program: &bytecode::Program) -> Option<(Vec<u8>, Vec<Relocation>)> {
    let mut assembler = Assembler::default();
    let fail = assembler.new_label();
    let exhausted = assembler.new_label();
    let stack_exhausted = assembler.new_label();
    let matched = assembler.new_label();

    // Prologue: the stack pointer starts at the supplied base, the limit is
    // base + capacity, assertion registers start clear, and every capture
    // slot starts unset.
    assembler.move_register(6, 4);
    assembler.add_reg(17, 4, 5);
    assembler.load_immediate32(14, 0);
    assembler.load_immediate32(15, 0);
    assembler.movn32(8, 0);
    for slot in 0..=program.group_count {
        let offset = (slot * 8) as u32;
        assembler.store32(8, 7, offset);
        assembler.store32(8, 7, offset + 4);
    }

    emit_code(
        &mut assembler,
        &program.code,
        program.group_count,
        program.flags.dot_all,
        fail,
        exhausted,
        stack_exhausted,
        matched,
        BacktrackBoundary::StackBase,
    )?;

    assembler.bind(matched);
    assembler.move_register(0, 2);
    assembler.ret();

    assembler.bind(fail);
    assembler.load_negative_return(0);
    assembler.ret();
    assembler.bind(exhausted);
    assembler.load_negative_return(1);
    assembler.ret();
    assembler.bind(stack_exhausted);
    assembler.load_negative_return(2);
    assembler.ret();

    assembler.finish()
}

#[derive(Clone, Copy)]
enum BacktrackBoundary {
    /// The whole attempt fails when the stack reaches its base.
    StackBase,
    /// An assertion fails when the stack reaches its saved boundary.
    Register(u32),
}

#[allow(clippy::too_many_arguments)]
fn emit_code(
    assembler: &mut Assembler,
    code: &[bytecode::Instr],
    group_count: usize,
    dot_all: bool,
    fail_target: usize,
    exhausted: usize,
    stack_exhausted: usize,
    match_target: usize,
    boundary: BacktrackBoundary,
) -> Option<()> {
    let entry_bytes = CHOICE_ENTRY_BYTES + ((group_count + 1) * 8) as u32;
    let labels: Vec<usize> = (0..code.len()).map(|_| assembler.new_label()).collect();
    let backtrack = assembler.new_label();
    for index in 0..code.len() {
        assembler.bind(labels[index]);
        match &code[index] {
            instruction @ (bytecode::Instr::Char(_)
            | bytecode::Instr::Any
            | bytecode::Instr::Class(_)
            | bytecode::Instr::Start
            | bytecode::Instr::End) => {
                emit_simple(assembler, instruction, backtrack, exhausted, dot_all)?;
            }
            bytecode::Instr::Split {
                preferred,
                alternative,
            } => {
                if *preferred >= code.len() || *alternative >= code.len() {
                    return None;
                }
                // Charge one unit for the choice, then save the alternative
                // continuation and position before running the preferred
                // branch.
                assembler.charge(exhausted);
                emit_choice_push(
                    assembler,
                    labels[*alternative],
                    stack_exhausted,
                    group_count,
                );
                assembler.branch(labels[*preferred]);
            }
            bytecode::Instr::Jump(target) => {
                if *target >= code.len() {
                    return None;
                }
                assembler.branch(labels[*target]);
            }
            bytecode::Instr::SaveStart(slot) => {
                if *slot > group_count {
                    return None;
                }
                assembler.charge(exhausted);
                assembler.store32(2, 7, (*slot * 8) as u32);
            }
            bytecode::Instr::SaveEnd(slot) => {
                if *slot > group_count {
                    return None;
                }
                assembler.charge(exhausted);
                assembler.store32(2, 7, (*slot * 8) as u32 + 4);
            }
            bytecode::Instr::Clear { first, last } => {
                if *first > *last || *last > group_count {
                    return None;
                }
                assembler.charge(exhausted);
                assembler.movn32(8, 0);
                for slot in *first..=*last {
                    let offset = (slot * 8) as u32;
                    assembler.store32(8, 7, offset);
                    assembler.store32(8, 7, offset + 4);
                }
            }
            bytecode::Instr::Assert {
                program,
                positive,
                direction,
            } => {
                if !matches!(direction, super::Direction::Forward)
                    || has_captures(&program.code)
                    || index + 1 >= code.len()
                {
                    return None;
                }
                // Save the enclosing assertion state, then run the body with
                // a local backtrack boundary so its choices cannot escape.
                assembler.charge(exhausted);
                assembler.add_imm64(8, 6, entry_bytes);
                assembler.compare64(8, 17);
                assembler.branch_cond(stack_exhausted, Condition::Hi);
                assembler.store64(14, 6, 0);
                assembler.store64(15, 6, 8);
                assembler.move_register(6, 8);
                assembler.move_register(14, 6);
                assembler.move_register(15, 2);

                let body_match = assembler.new_label();
                let body_fail = assembler.new_label();
                emit_code(
                    assembler,
                    &program.code,
                    group_count,
                    dot_all,
                    body_fail,
                    exhausted,
                    stack_exhausted,
                    body_match,
                    BacktrackBoundary::Register(14),
                )?;

                assembler.bind(body_match);
                emit_assert_exit(assembler, entry_bytes);
                if *positive {
                    assembler.branch(labels[index + 1]);
                } else {
                    assembler.branch(fail_target);
                }

                assembler.bind(body_fail);
                emit_assert_exit(assembler, entry_bytes);
                if *positive {
                    assembler.branch(fail_target);
                } else {
                    assembler.branch(labels[index + 1]);
                }
            }
            bytecode::Instr::Match => assembler.branch(match_target),
            _ => return None,
        }
    }

    // Local backtracking routine. It stops at the boundary and delegates to
    // the caller, which decides whether that is a whole-attempt failure or an
    // assertion failure.
    assembler.bind(backtrack);
    match boundary {
        BacktrackBoundary::StackBase => assembler.compare64(6, 4),
        BacktrackBoundary::Register(register) => assembler.compare64(6, register),
    }
    assembler.branch_cond(fail_target, Condition::Eq);
    assembler.sub_imm64(6, 6, entry_bytes);
    assembler.load64(2, 6, 8);
    for slot in 0..=group_count {
        let offset = CHOICE_ENTRY_BYTES + (slot * 8) as u32;
        assembler.load32(10, 6, offset);
        assembler.store32(10, 7, (slot * 8) as u32);
        assembler.load32(10, 6, offset + 4);
        assembler.store32(10, 7, (slot * 8) as u32 + 4);
    }
    assembler.load64(9, 6, 0);
    assembler.branch_register(9);
    Some(())
}

fn emit_assert_exit(assembler: &mut Assembler, entry_bytes: u32) {
    // x14 is the assertion boundary and x15 the saved input position. The
    // assertion frame occupies one full choice entry immediately below the
    // boundary, so the depth budget counts assertions and choices alike.
    assembler.sub_imm64(6, 14, entry_bytes);
    assembler.move_register(2, 15);
    assembler.load64(15, 6, 8);
    assembler.load64(14, 6, 0);
}

fn emit_choice_push(
    assembler: &mut Assembler,
    continuation: usize,
    stack_exhausted: usize,
    group_count: usize,
) {
    let entry_bytes = CHOICE_ENTRY_BYTES + ((group_count + 1) * 8) as u32;
    assembler.add_imm64(8, 6, entry_bytes);
    assembler.compare64(8, 17);
    assembler.branch_cond(stack_exhausted, Condition::Hi);
    assembler.adr(9, continuation);
    assembler.store64(9, 6, 0);
    assembler.store64(2, 6, 8);
    for slot in 0..=group_count {
        let offset = (slot * 8) as u32;
        assembler.load32(10, 7, offset);
        assembler.store32(10, 6, CHOICE_ENTRY_BYTES + offset);
        assembler.load32(10, 7, offset + 4);
        assembler.store32(10, 6, CHOICE_ENTRY_BYTES + offset + 4);
    }
    assembler.move_register(6, 8);
}

fn emit_simple(
    assembler: &mut Assembler,
    instruction: &bytecode::Instr,
    fail: usize,
    exhausted: usize,
    dot_all: bool,
) -> Option<()> {
    match instruction {
        bytecode::Instr::Char(ch) => {
            assembler.charge(exhausted);
            assembler.bounds_check(fail);
            assembler.load_code_unit();
            assembler.load_immediate32(10, *ch as u16);
            assembler.compare32(9, 10);
            assembler.branch_cond(fail, Condition::Ne);
            assembler.advance();
        }
        bytecode::Instr::Any => {
            assembler.charge(exhausted);
            assembler.bounds_check(fail);
            assembler.load_code_unit();
            if !dot_all {
                for newline in [0x000a, 0x000d, 0x2028, 0x2029] {
                    assembler.load_immediate32(10, newline);
                    assembler.compare32(9, 10);
                    assembler.branch_cond(fail, Condition::Eq);
                }
            }
            assembler.advance();
        }
        bytecode::Instr::Class(class) => {
            assembler.charge(exhausted);
            assembler.bounds_check(fail);
            assembler.load_code_unit();
            let class_matched = assembler.new_label();
            if class.ranges.is_empty() {
                if !class.negated {
                    assembler.branch(fail);
                } else {
                    assembler.advance();
                }
                return Some(());
            }
            for &(lo, hi) in &class.ranges {
                if lo > 0xffff || hi > 0xffff {
                    return None;
                }
                let next = assembler.new_label();
                assembler.load_immediate32(10, lo as u16);
                assembler.compare32(9, 10);
                assembler.branch_cond(next, Condition::Lo);
                assembler.load_immediate32(10, hi as u16);
                assembler.compare32(9, 10);
                assembler.branch_cond(next, Condition::Hi);
                if class.negated {
                    assembler.branch(fail);
                } else {
                    assembler.branch(class_matched);
                }
                assembler.bind(next);
            }
            if class.negated {
                assembler.advance();
            } else {
                assembler.branch(fail);
            }
            assembler.bind(class_matched);
            if !class.negated {
                assembler.advance();
            }
        }
        bytecode::Instr::Start => assembler.branch_cond_nonzero(2, fail),
        bytecode::Instr::End => {
            assembler.compare64(2, 1);
            assembler.branch_cond(fail, Condition::Ne);
        }
        _ => return None,
    }
    Some(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Condition {
    Eq = 0,
    Ne = 1,
    Hs = 2,
    Lo = 3,
    Hi = 8,
}

#[derive(Clone, Copy)]
enum PendingRelocation {
    Branch26 {
        at: usize,
        label: usize,
    },
    Cond19 {
        at: usize,
        label: usize,
        condition: Condition,
    },
    Adr {
        at: usize,
        label: usize,
    },
}

#[derive(Default)]
struct Assembler {
    words: Vec<u32>,
    labels: Vec<Option<usize>>,
    relocations: Vec<PendingRelocation>,
    too_large: bool,
}

impl Assembler {
    fn new_label(&mut self) -> usize {
        self.labels.push(None);
        self.labels.len() - 1
    }

    fn bind(&mut self, label: usize) {
        self.labels[label] = Some(self.words.len());
    }

    fn emit(&mut self, word: u32) {
        if self.words.len() >= MAX_JIT_WORDS {
            self.too_large = true;
            return;
        }
        self.words.push(word);
    }

    fn charge(&mut self, exhausted: usize) {
        self.emit(encode_cbz64(3, 0));
        self.relocations.push(PendingRelocation::Cond19 {
            at: self.words.len() - 1,
            label: exhausted,
            condition: Condition::Eq,
        });
        self.emit(encode_sub_imm64(3, 3, 1));
    }

    fn bounds_check(&mut self, fail: usize) {
        self.compare64(2, 1);
        self.branch_cond(fail, Condition::Hs);
    }

    fn load_code_unit(&mut self) {
        self.emit(encode_add_reg64(8, 2, 2));
        self.emit(encode_ldrh_reg(9, 0, 8));
    }

    fn advance(&mut self) {
        self.emit(encode_add_imm64(2, 2, 1));
    }

    fn load_immediate32(&mut self, register: u32, value: u16) {
        self.emit(encode_movz32(register, value));
    }

    fn compare32(&mut self, left: u32, right: u32) {
        self.emit(encode_subs_reg32(31, left, right));
    }

    fn compare64(&mut self, left: u32, right: u32) {
        self.emit(encode_subs_reg64(31, left, right));
    }

    fn add_reg(&mut self, destination: u32, left: u32, right: u32) {
        self.emit(encode_add_reg64(destination, left, right));
    }

    fn add_imm64(&mut self, destination: u32, source: u32, immediate: u32) {
        self.emit(encode_add_imm64(destination, source, immediate));
    }

    fn sub_imm64(&mut self, destination: u32, source: u32, immediate: u32) {
        self.emit(encode_sub_imm64(destination, source, immediate));
    }

    fn store64(&mut self, source: u32, base: u32, offset: u32) {
        self.emit(encode_str64(source, base, offset));
    }

    fn load64(&mut self, destination: u32, base: u32, offset: u32) {
        self.emit(encode_ldr64(destination, base, offset));
    }

    fn store32(&mut self, source: u32, base: u32, offset: u32) {
        self.emit(encode_str32(source, base, offset));
    }

    fn load32(&mut self, destination: u32, base: u32, offset: u32) {
        self.emit(encode_ldr32(destination, base, offset));
    }

    fn movn32(&mut self, register: u32, value: u16) {
        self.emit(encode_movn32(register, value));
    }

    fn branch(&mut self, label: usize) {
        let at = self.words.len();
        self.emit(encode_b(0));
        self.relocations
            .push(PendingRelocation::Branch26 { at, label });
    }

    fn branch_cond(&mut self, label: usize, condition: Condition) {
        let at = self.words.len();
        self.emit(encode_b_cond(condition, 0));
        self.relocations.push(PendingRelocation::Cond19 {
            at,
            label,
            condition,
        });
    }

    fn branch_cond_nonzero(&mut self, register: u32, label: usize) {
        let at = self.words.len();
        self.emit(encode_cbnz64(register, 0));
        self.relocations.push(PendingRelocation::Cond19 {
            at,
            label,
            condition: Condition::Ne,
        });
    }

    fn branch_register(&mut self, register: u32) {
        self.emit(encode_br(register));
    }

    fn adr(&mut self, register: u32, label: usize) {
        let at = self.words.len();
        self.emit(encode_adr(register));
        self.relocations.push(PendingRelocation::Adr { at, label });
    }

    fn move_register(&mut self, destination: u32, source: u32) {
        self.emit(encode_mov_reg64(destination, source));
    }

    fn load_negative_return(&mut self, value: u16) {
        self.emit(encode_movn64(0, value));
    }

    fn ret(&mut self) {
        self.emit(0xD65F_03C0);
    }

    fn finish(mut self) -> Option<(Vec<u8>, Vec<Relocation>)> {
        if self.too_large {
            return None;
        }
        let mut resolved = Vec::with_capacity(self.relocations.len());
        for relocation in self.relocations {
            let (at, label, kind) = match relocation {
                PendingRelocation::Branch26 { at, label } => (at, label, RelocationKind::Branch26),
                PendingRelocation::Cond19 {
                    at,
                    label,
                    condition,
                } => (at, label, RelocationKind::CondBranch19(condition as u8)),
                PendingRelocation::Adr { at, label } => (at, label, RelocationKind::Adr),
            };
            let target = self.labels.get(label).copied().flatten()?;
            let displacement = target as isize - at as isize;
            match kind {
                RelocationKind::Branch26 => {
                    if !(-(1 << 25)..(1 << 25)).contains(&displacement) {
                        return None;
                    }
                    self.words[at] =
                        (self.words[at] & !0x03FF_FFFF) | (displacement as u32 & 0x03FF_FFFF);
                }
                RelocationKind::CondBranch19(_) => {
                    if !(-(1 << 18)..(1 << 18)).contains(&displacement) {
                        return None;
                    }
                    self.words[at] =
                        (self.words[at] & !(0x7FFFF << 5)) | ((displacement as u32 & 0x7FFFF) << 5);
                }
                RelocationKind::Adr => {
                    let byte_displacement = displacement * 4;
                    if !(-(1 << 20)..(1 << 20)).contains(&byte_displacement) {
                        return None;
                    }
                    let immediate = byte_displacement as u32;
                    let immlo = immediate & 3;
                    let immhi = (immediate >> 2) & 0x7FFFF;
                    self.words[at] = (self.words[at] & 0x9F00_001F) | (immlo << 29) | (immhi << 5);
                }
            }
            resolved.push(Relocation {
                offset: at * 4,
                target: target * 4,
                kind,
            });
        }
        let mut code = Vec::with_capacity(self.words.len() * 4);
        for word in self.words {
            code.extend_from_slice(&word.to_le_bytes());
        }
        Some((code, resolved))
    }
}

fn encode_movz32(register: u32, value: u16) -> u32 {
    0x5280_0000 | ((value as u32) << 5) | register
}

fn encode_movn32(register: u32, value: u16) -> u32 {
    0x1280_0000 | ((value as u32) << 5) | register
}

fn encode_movn64(register: u32, value: u16) -> u32 {
    0x9280_0000 | ((value as u32) << 5) | register
}

fn encode_add_imm64(destination: u32, source: u32, immediate: u32) -> u32 {
    0x9100_0000 | ((immediate & 0xfff) << 10) | (source << 5) | destination
}

fn encode_sub_imm64(destination: u32, source: u32, immediate: u32) -> u32 {
    0xD100_0000 | ((immediate & 0xfff) << 10) | (source << 5) | destination
}

fn encode_add_reg64(destination: u32, left: u32, right: u32) -> u32 {
    0x8B00_0000 | (right << 16) | (left << 5) | destination
}

fn encode_subs_reg64(destination: u32, left: u32, right: u32) -> u32 {
    0xEB00_0000 | (right << 16) | (left << 5) | destination
}

fn encode_subs_reg32(destination: u32, left: u32, right: u32) -> u32 {
    0x6B00_0000 | (right << 16) | (left << 5) | destination
}

fn encode_mov_reg64(destination: u32, source: u32) -> u32 {
    0xAA00_0000 | (source << 16) | (31 << 5) | destination
}

fn encode_cbz64(register: u32, displacement: u32) -> u32 {
    0xB400_0000 | ((displacement & 0x7ffff) << 5) | register
}

fn encode_cbnz64(register: u32, displacement: u32) -> u32 {
    0xB500_0000 | ((displacement & 0x7ffff) << 5) | register
}

fn encode_b(displacement: u32) -> u32 {
    0x1400_0000 | (displacement & 0x03ff_ffff)
}

fn encode_b_cond(condition: Condition, displacement: u32) -> u32 {
    0x5400_0000 | ((displacement & 0x7ffff) << 5) | condition as u32
}

fn encode_ldrh_reg(destination: u32, base: u32, index: u32) -> u32 {
    0x7860_0000 | (index << 16) | (3 << 13) | (base << 5) | destination
}

fn encode_str64(source: u32, base: u32, offset: u32) -> u32 {
    0xF900_0000 | (((offset / 8) & 0xfff) << 10) | (base << 5) | source
}

fn encode_ldr64(destination: u32, base: u32, offset: u32) -> u32 {
    0xF940_0000 | (((offset / 8) & 0xfff) << 10) | (base << 5) | destination
}

fn encode_str32(source: u32, base: u32, offset: u32) -> u32 {
    0xB900_0000 | (((offset / 4) & 0xfff) << 10) | (base << 5) | source
}

fn encode_ldr32(destination: u32, base: u32, offset: u32) -> u32 {
    0xB940_0000 | (((offset / 4) & 0xfff) << 10) | (base << 5) | destination
}

fn encode_adr(register: u32) -> u32 {
    0x1000_0000 | register
}

fn encode_br(register: u32) -> u32 {
    0xD61F_0000 | (register << 5)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Decoded {
    Movz {
        sf: bool,
        register: u32,
        value: u16,
    },
    Movn {
        sf: bool,
        register: u32,
        value: u16,
    },
    Mov {
        destination: u32,
        source: u32,
    },
    AddImm {
        destination: u32,
        source: u32,
        immediate: u32,
    },
    SubImm {
        destination: u32,
        source: u32,
        immediate: u32,
    },
    AddReg {
        destination: u32,
        left: u32,
        right: u32,
    },
    CmpImm64 {
        left: u32,
        immediate: u32,
    },
    CmpReg64 {
        left: u32,
        right: u32,
    },
    CmpReg32 {
        left: u32,
        right: u32,
    },
    Cbz64 {
        register: u32,
        displacement: i32,
    },
    Cbnz64 {
        register: u32,
        displacement: i32,
    },
    Branch {
        displacement: i32,
    },
    BranchCond {
        condition: Condition,
        displacement: i32,
    },
    LoadHalfReg {
        destination: u32,
        base: u32,
        index: u32,
    },
    Str64 {
        source: u32,
        base: u32,
        offset: u32,
    },
    Ldr64 {
        destination: u32,
        base: u32,
        offset: u32,
    },
    Str32 {
        source: u32,
        base: u32,
        offset: u32,
    },
    Ldr32 {
        destination: u32,
        base: u32,
        offset: u32,
    },
    Adr {
        register: u32,
        displacement: i32,
    },
    Br {
        register: u32,
    },
    Ret,
}

fn decode(word: u32) -> Option<Decoded> {
    if word == 0xD65F_03C0 {
        return Some(Decoded::Ret);
    }
    if word & 0x7F80_0000 == 0x5280_0000 {
        let sf = word >> 31 != 0;
        let hw = (word >> 21) & 3;
        if hw != 0 {
            return None;
        }
        return Some(Decoded::Movz {
            sf,
            register: word & 31,
            value: ((word >> 5) & 0xffff) as u16,
        });
    }
    if word & 0x7F80_0000 == 0x1280_0000 {
        let sf = word >> 31 != 0;
        let hw = (word >> 21) & 3;
        if hw != 0 {
            return None;
        }
        return Some(Decoded::Movn {
            sf,
            register: word & 31,
            value: ((word >> 5) & 0xffff) as u16,
        });
    }
    if word & 0xFFE0_FFE0 == 0xAA00_03E0 {
        return Some(Decoded::Mov {
            destination: word & 31,
            source: (word >> 16) & 31,
        });
    }
    if word & 0xFF00_0000 == 0x9100_0000 {
        return Some(Decoded::AddImm {
            destination: word & 31,
            source: (word >> 5) & 31,
            immediate: (word >> 10) & 0xfff,
        });
    }
    if word & 0xFF00_0000 == 0xD100_0000 {
        return Some(Decoded::SubImm {
            destination: word & 31,
            source: (word >> 5) & 31,
            immediate: (word >> 10) & 0xfff,
        });
    }
    if word & 0xFF20_0000 == 0x8B00_0000 {
        return Some(Decoded::AddReg {
            destination: word & 31,
            left: (word >> 5) & 31,
            right: (word >> 16) & 31,
        });
    }
    if word & 0xFF20_0000 == 0xEB00_0000 && word & 31 == 31 {
        return Some(Decoded::CmpReg64 {
            left: (word >> 5) & 31,
            right: (word >> 16) & 31,
        });
    }
    if word & 0xFF20_0000 == 0x6B00_0000 && word & 31 == 31 {
        return Some(Decoded::CmpReg32 {
            left: (word >> 5) & 31,
            right: (word >> 16) & 31,
        });
    }
    if word & 0xFF00_0000 == 0xF100_0000 && word & 31 == 31 {
        return Some(Decoded::CmpImm64 {
            left: (word >> 5) & 31,
            immediate: (word >> 10) & 0xfff,
        });
    }
    if word & 0xFFC0_0000 == 0xF900_0000 {
        return Some(Decoded::Str64 {
            source: word & 31,
            base: (word >> 5) & 31,
            offset: ((word >> 10) & 0xfff) * 8,
        });
    }
    if word & 0xFFC0_0000 == 0xF940_0000 {
        return Some(Decoded::Ldr64 {
            destination: word & 31,
            base: (word >> 5) & 31,
            offset: ((word >> 10) & 0xfff) * 8,
        });
    }
    if word & 0xFFC0_0000 == 0xB900_0000 {
        return Some(Decoded::Str32 {
            source: word & 31,
            base: (word >> 5) & 31,
            offset: ((word >> 10) & 0xfff) * 4,
        });
    }
    if word & 0xFFC0_0000 == 0xB940_0000 {
        return Some(Decoded::Ldr32 {
            destination: word & 31,
            base: (word >> 5) & 31,
            offset: ((word >> 10) & 0xfff) * 4,
        });
    }
    if word & 0x9F00_0000 == 0x1000_0000 {
        let immlo = (word >> 29) & 3;
        let immhi = (word >> 5) & 0x7ffff;
        let displacement = sign_extend(((immhi << 2) | immlo) as i32, 21);
        return Some(Decoded::Adr {
            register: word & 31,
            displacement,
        });
    }
    if word & 0xFFFF_FC1F == 0xD61F_0000 {
        return Some(Decoded::Br {
            register: (word >> 5) & 31,
        });
    }
    if word & 0x7F00_0000 == 0x3400_0000 || word & 0x7F00_0000 == 0x3500_0000 {
        let nonzero = word & 0x0100_0000 != 0;
        let displacement = sign_extend(((word >> 5) & 0x7ffff) as i32, 19);
        return Some(if nonzero {
            Decoded::Cbnz64 {
                register: word & 31,
                displacement,
            }
        } else {
            Decoded::Cbz64 {
                register: word & 31,
                displacement,
            }
        });
    }
    if word & 0xFC00_0000 == 0x1400_0000 {
        return Some(Decoded::Branch {
            displacement: sign_extend((word & 0x03ff_ffff) as i32, 26),
        });
    }
    if word & 0xFF00_0010 == 0x5400_0000 {
        let condition = match word & 15 {
            0 => Condition::Eq,
            1 => Condition::Ne,
            2 => Condition::Hs,
            3 => Condition::Lo,
            8 => Condition::Hi,
            _ => return None,
        };
        return Some(Decoded::BranchCond {
            condition,
            displacement: sign_extend(((word >> 5) & 0x7ffff) as i32, 19),
        });
    }
    if word & 0xFFE0_0C00 == 0x7860_0000 && (word >> 13) & 7 == 3 && (word >> 12) & 1 == 0 {
        return Some(Decoded::LoadHalfReg {
            destination: word & 31,
            base: (word >> 5) & 31,
            index: (word >> 16) & 31,
        });
    }
    None
}

fn sign_extend(value: i32, bits: u32) -> i32 {
    (value << (32 - bits)) >> (32 - bits)
}

/// The simulator's sparse view of the plan's virtual memory.
struct Memory<'a> {
    input: &'a [u16],
    stack: Vec<u8>,
    stack_capacity: usize,
    captures: Vec<u8>,
}

impl<'a> Memory<'a> {
    fn new(input: &'a [u16], stack_capacity: usize, capture_bytes: usize) -> Self {
        Self {
            input,
            stack: Vec::new(),
            stack_capacity,
            captures: vec![0xff; capture_bytes],
        }
    }

    fn load(&self, address: u64, bytes: usize) -> Result<u64, SimError> {
        let end = address.checked_add(bytes as u64).ok_or(SimError::Memory)?;
        let input_end = SIM_INPUT_BASE.saturating_add((self.input.len() as u64) * 2);
        if address >= SIM_INPUT_BASE && end <= input_end {
            if bytes != 2 {
                return Err(SimError::Memory);
            }
            let offset = address - SIM_INPUT_BASE;
            if !offset.is_multiple_of(2) {
                return Err(SimError::Memory);
            }
            let index = (offset / 2) as usize;
            return Ok(u64::from(self.input[index]));
        }
        let stack_end = SIM_STACK_BASE.saturating_add(self.stack_capacity as u64);
        if address >= SIM_STACK_BASE && end <= stack_end {
            let offset = (address - SIM_STACK_BASE) as usize;
            let slice = self
                .stack
                .get(offset..offset + bytes)
                .ok_or(SimError::Memory)?;
            return Ok(read_le(slice));
        }
        let capture_end = SIM_CAPTURE_BASE.saturating_add(self.captures.len() as u64);
        if address >= SIM_CAPTURE_BASE && end <= capture_end {
            let offset = (address - SIM_CAPTURE_BASE) as usize;
            let slice = self
                .captures
                .get(offset..offset + bytes)
                .ok_or(SimError::Memory)?;
            return Ok(read_le(slice));
        }
        Err(SimError::Memory)
    }

    fn store(&mut self, address: u64, bytes: usize, value: u64) -> Result<(), SimError> {
        let end = address.checked_add(bytes as u64).ok_or(SimError::Memory)?;
        let stack_end = SIM_STACK_BASE.saturating_add(self.stack_capacity as u64);
        if address >= SIM_STACK_BASE && end <= stack_end {
            let offset = (address - SIM_STACK_BASE) as usize;
            let target = offset + bytes;
            if target > self.stack.len() {
                self.stack.resize(target, 0);
            }
            write_le(&mut self.stack[offset..target], value, bytes);
            return Ok(());
        }
        let capture_end = SIM_CAPTURE_BASE.saturating_add(self.captures.len() as u64);
        if address >= SIM_CAPTURE_BASE && end <= capture_end {
            let offset = (address - SIM_CAPTURE_BASE) as usize;
            write_le(&mut self.captures[offset..offset + bytes], value, bytes);
            return Ok(());
        }
        Err(SimError::Memory)
    }
}

fn read_le(bytes: &[u8]) -> u64 {
    let mut value = 0u64;
    for (index, byte) in bytes.iter().enumerate() {
        value |= u64::from(*byte) << (index * 8);
    }
    value
}

fn write_le(bytes: &mut [u8], value: u64, size: usize) {
    for (index, byte) in bytes.iter_mut().enumerate().take(size) {
        *byte = (value >> (index * 8)) as u8;
    }
}

fn simulate(
    code: &[u8],
    input: &[u16],
    start: usize,
    work_limit: u64,
    stack_capacity: usize,
    group_count: usize,
) -> Result<Attempt, (SimError, u64)> {
    let mut registers = [0u64; 18];
    registers[3] = work_limit;
    match simulate_inner(
        code,
        input,
        start,
        work_limit,
        stack_capacity,
        group_count,
        &mut registers,
    ) {
        Ok(attempt) => Ok(attempt),
        Err(error) => Err((error, work_limit.saturating_sub(registers[3]))),
    }
}

fn simulate_inner(
    code: &[u8],
    input: &[u16],
    start: usize,
    work_limit: u64,
    stack_capacity: usize,
    group_count: usize,
    registers: &mut [u64; 18],
) -> Result<Attempt, SimError> {
    let capture_bytes = (group_count + 1) * 8;
    registers[0] = SIM_INPUT_BASE;
    registers[1] = input.len() as u64;
    registers[2] = start as u64;
    registers[3] = work_limit;
    registers[4] = SIM_STACK_BASE;
    registers[5] = stack_capacity as u64;
    registers[6] = SIM_STACK_BASE;
    registers[7] = SIM_CAPTURE_BASE;
    let mut memory = Memory::new(input, stack_capacity, capture_bytes);
    let mut last_compare = (0u64, 0u64);
    let mut pc = 0usize;
    let mut executed = 0usize;
    loop {
        if pc + 4 > code.len() {
            return Err(SimError::Pc);
        }
        executed += 1;
        if executed > MAX_SIM_INSTRUCTIONS {
            return Err(SimError::InstructionLimit);
        }
        let word = u32::from_le_bytes([code[pc], code[pc + 1], code[pc + 2], code[pc + 3]]);
        let instruction = decode(word).ok_or(SimError::Decode)?;
        pc += 4;
        match instruction {
            Decoded::Movz {
                sf,
                register,
                value,
            } => {
                let value = u64::from(value);
                registers[register as usize] = if sf { value } else { value & 0xffff_ffff };
            }
            Decoded::Movn {
                sf,
                register,
                value,
            } => {
                let value = !u64::from(value);
                registers[register as usize] = if sf { value } else { value & 0xffff_ffff };
            }
            Decoded::Mov {
                destination,
                source,
            } => registers[destination as usize] = registers[source as usize],
            Decoded::AddImm {
                destination,
                source,
                immediate,
            } => {
                registers[destination as usize] =
                    registers[source as usize].wrapping_add(u64::from(immediate));
            }
            Decoded::SubImm {
                destination,
                source,
                immediate,
            } => {
                registers[destination as usize] =
                    registers[source as usize].wrapping_sub(u64::from(immediate));
            }
            Decoded::AddReg {
                destination,
                left,
                right,
            } => {
                registers[destination as usize] =
                    registers[left as usize].wrapping_add(registers[right as usize]);
            }
            Decoded::CmpImm64 { left, immediate } => {
                last_compare = (registers[left as usize], u64::from(immediate));
            }
            Decoded::CmpReg64 { left, right } => {
                last_compare = (registers[left as usize], registers[right as usize]);
            }
            Decoded::CmpReg32 { left, right } => {
                last_compare = (
                    registers[left as usize] & 0xffff_ffff,
                    registers[right as usize] & 0xffff_ffff,
                );
            }
            Decoded::Cbz64 {
                register,
                displacement,
            } => {
                if registers[register as usize] == 0 {
                    pc = branch_target(pc, displacement)?;
                }
            }
            Decoded::Cbnz64 {
                register,
                displacement,
            } => {
                if registers[register as usize] != 0 {
                    pc = branch_target(pc, displacement)?;
                }
            }
            Decoded::Branch { displacement } => {
                pc = branch_target(pc, displacement)?;
            }
            Decoded::BranchCond {
                condition,
                displacement,
            } => {
                if condition_holds(condition, last_compare) {
                    pc = branch_target(pc, displacement)?;
                }
            }
            Decoded::LoadHalfReg {
                destination,
                base,
                index,
            } => {
                let address = registers[base as usize].wrapping_add(registers[index as usize]);
                let value = memory.load(address, 2)?;
                registers[destination as usize] = value;
            }
            Decoded::Str64 {
                source,
                base,
                offset,
            } => {
                let value = if source == 31 {
                    0
                } else {
                    registers[source as usize]
                };
                let address = registers[base as usize].wrapping_add(u64::from(offset));
                memory.store(address, 8, value)?;
            }
            Decoded::Ldr64 {
                destination,
                base,
                offset,
            } => {
                let address = registers[base as usize].wrapping_add(u64::from(offset));
                let value = memory.load(address, 8)?;
                if destination != 31 {
                    registers[destination as usize] = value;
                }
            }
            Decoded::Str32 {
                source,
                base,
                offset,
            } => {
                let value = if source == 31 {
                    0
                } else {
                    registers[source as usize] & 0xffff_ffff
                };
                let address = registers[base as usize].wrapping_add(u64::from(offset));
                memory.store(address, 4, value)?;
            }
            Decoded::Ldr32 {
                destination,
                base,
                offset,
            } => {
                let address = registers[base as usize].wrapping_add(u64::from(offset));
                let value = memory.load(address, 4)?;
                if destination != 31 {
                    registers[destination as usize] = value & 0xffff_ffff;
                }
            }
            Decoded::Adr {
                register,
                displacement,
            } => {
                let address =
                    SIM_CODE_BASE.wrapping_add((pc as i64 - 4 + displacement as i64) as u64);
                registers[register as usize] = address;
            }
            Decoded::Br { register } => {
                let address = registers[register as usize];
                let relative = address.checked_sub(SIM_CODE_BASE).ok_or(SimError::Pc)?;
                if relative % 4 != 0 {
                    return Err(SimError::Pc);
                }
                pc = relative as usize;
            }
            Decoded::Ret => {
                let outcome = match registers[0] as i64 {
                    -1 => Outcome::NoMatch,
                    -2 => Outcome::Exhausted,
                    -3 => Outcome::StackExhausted,
                    end if end >= 0 => Outcome::Match(end as usize),
                    _ => return Err(SimError::Memory),
                };
                let used = work_limit.saturating_sub(registers[3]);
                let mut captures = vec![None; group_count + 1];
                if let Outcome::Match(end) = outcome {
                    captures[0] = Some((start, end));
                    for (index, capture) in captures.iter_mut().enumerate().skip(1) {
                        let offset = (index * 8) as u64;
                        let start_slot = memory.load(SIM_CAPTURE_BASE + offset, 4)?;
                        let end_slot = memory.load(SIM_CAPTURE_BASE + offset + 4, 4)?;
                        if start_slot != u64::from(u32::MAX) && end_slot != u64::from(u32::MAX) {
                            *capture = Some((start_slot as usize, end_slot as usize));
                        }
                    }
                }
                return Ok(Attempt {
                    outcome,
                    work: used,
                    captures,
                });
            }
        }
    }
}

fn branch_target(pc: usize, displacement: i32) -> Result<usize, SimError> {
    // `pc` is already past the fetched instruction; ARM64 branch offsets are
    // relative to the branch instruction itself.
    let target = pc as isize - 4 + displacement as isize * 4;
    if target < 0 {
        return Err(SimError::Pc);
    }
    Ok(target as usize)
}

fn condition_holds(condition: Condition, compare: (u64, u64)) -> bool {
    match condition {
        Condition::Eq => compare.0 == compare.1,
        Condition::Ne => compare.0 != compare.1,
        Condition::Hs => compare.0 >= compare.1,
        Condition::Lo => compare.0 < compare.1,
        Condition::Hi => compare.0 > compare.1,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Limits, Match, MatchError, Regex};
    use super::*;

    fn jit_plan(pattern: &str, flags: &str) -> Option<Plan> {
        let regex = Regex::new(pattern, flags).expect("pattern compiles");
        compile(&regex.program)
    }

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn span(result: &Option<Match>) -> Option<(usize, usize)> {
        result.as_ref().map(|matched| (matched.start, matched.end))
    }

    #[test]
    fn randomized_jit_equivalence() {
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

        fn atom(rng: &mut Rng) -> &'static str {
            const ATOMS: &[&str] = &["a", "b", "[ab]", "[a-c]", "[^a]", ".", "c"];
            ATOMS[rng.below(ATOMS.len())]
        }

        const CHARS: &[&str] = &["a", "b", "c", "\n"];
        let mut rng = Rng(0x5157_1234_9876);
        for _ in 0..400 {
            let mut pattern = String::new();
            if rng.below(4) == 0 {
                pattern.push('^');
            }
            for _ in 0..1 + rng.below(4) {
                pattern.push_str(atom(&mut rng));
                match rng.below(8) {
                    0 => pattern.push_str("{2}"),
                    1 => pattern.push_str("{0,2}"),
                    2 => pattern.push_str("{1,2}"),
                    3 => pattern.push('?'),
                    4 => pattern.push_str("??"),
                    _ => {}
                }
            }
            if rng.below(4) == 0 {
                pattern.push('$');
            }
            if rng.below(3) == 0 {
                let branch = |rng: &mut Rng| {
                    let mut text = String::new();
                    for _ in 0..1 + rng.below(2) {
                        text.push_str(atom(rng));
                        if rng.below(5) == 0 {
                            text.push_str("{0,2}");
                        }
                    }
                    text
                };
                let suffix = if rng.below(2) == 0 {
                    atom(&mut rng)
                } else {
                    ""
                };
                pattern = format!("(?:{}|{}){}", branch(&mut rng), branch(&mut rng), suffix);
            }
            let Some(plan) = jit_plan(&pattern, "") else {
                continue;
            };
            for chunk in plan.code().chunks(4) {
                let word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                assert!(decode(word).is_some(), "{pattern}: {word:#010x}");
            }
            let reference = Regex::new(&pattern, "").unwrap();
            let mut input = String::new();
            for _ in 0..rng.below(6) {
                input.push_str(CHARS[rng.below(CHARS.len())]);
            }
            let input = units(&input);
            for start in 0..=input.len() {
                let expected = reference
                    .exec_from(&input, start)
                    .unwrap()
                    .filter(|matched| matched.start == start);
                let actual = plan.match_at(&input, start, 10_000).unwrap();
                match (expected, actual) {
                    (Some(matched), Outcome::Match(end)) => assert_eq!(end, matched.end),
                    (None, Outcome::NoMatch) => {}
                    (expected, actual) => {
                        panic!("{pattern:?} start {start}: expected {expected:?}, got {actual:?}")
                    }
                }
            }
        }
    }

    #[test]
    fn regex_jit_path_selection_and_counters() {
        let mut regex = Regex::new("abc", "").unwrap();
        assert!(!regex.jit_requested());
        assert!(!regex.jit_ready());
        regex.set_jit_enabled(true);
        assert!(regex.jit_requested());
        assert!(regex.jit_ready());
        let summary = regex.jit_plan_summary().expect("plan summary");
        assert!(summary.code_bytes > 0);
        assert!(!summary.relocations.is_empty());
        assert_eq!(summary.prefix, vec![b'a' as u16, b'b' as u16, b'c' as u16]);
        assert_eq!(summary.work_per_attempt, 3);

        regex.reset_jit_stats();
        let matched = regex.exec_str("abc", 0).unwrap().expect("match");
        assert_eq!((matched.start, matched.end), (0, 3));
        let stats = regex.jit_stats();
        assert_eq!(stats.searches, 1);
        assert_eq!(stats.matches, 1);
        assert_eq!(stats.work, 4);

        regex.set_jit_enabled(false);
        assert!(!regex.jit_requested());
        assert!(!regex.jit_ready());
        assert!(regex.jit_plan_summary().is_none());

        // JIT takes precedence when both opt-in engines are enabled.
        regex.set_bytecode_enabled(true);
        regex.set_jit_enabled(true);
        regex.reset_jit_stats();
        assert!(regex.exec_str("abc", 0).unwrap().is_some());
        assert_eq!(regex.jit_stats().searches, 1);
    }

    #[test]
    fn regex_jit_budget_edges_charge_prefix_scans() {
        let mut regex = Regex::new("abc", "").unwrap();
        regex.set_jit_enabled(true);
        regex.set_limits(Limits {
            max_steps: 4,
            max_stack_depth: 64,
        });
        assert!(regex.exec_str("abc", 0).unwrap().is_some());

        regex.reset_jit_stats();
        regex.set_limits(Limits {
            max_steps: 3,
            max_stack_depth: 64,
        });
        assert_eq!(regex.exec_str("abc", 0), Err(MatchError::StepLimit));
        let stats = regex.jit_stats();
        assert_eq!(stats.exhausted, 1);
        assert_eq!(stats.work, 3);

        // Four skipped prefix starts, one examined start and three atoms.
        regex.reset_jit_stats();
        regex.set_limits(Limits {
            max_steps: 7,
            max_stack_depth: 64,
        });
        assert_eq!(regex.exec_str("xxxxabc", 0), Err(MatchError::StepLimit));
        assert_eq!(regex.jit_stats().work, 7);
        regex.set_limits(Limits {
            max_steps: 8,
            max_stack_depth: 64,
        });
        assert_eq!(span(&regex.exec_str("xxxxabc", 0).unwrap()), Some((4, 7)));
    }

    #[test]
    fn regex_jit_respects_sticky_and_global_starts() {
        let mut sticky = Regex::new("abc", "y").unwrap();
        sticky.set_jit_enabled(true);
        assert!(sticky.jit_ready());
        assert!(sticky.exec_str("xabc", 0).unwrap().is_none());
        assert_eq!(span(&sticky.exec_str("xabc", 1).unwrap()), Some((1, 4)));

        let mut global = Regex::new("abc", "g").unwrap();
        global.set_jit_enabled(true);
        assert_eq!(span(&global.exec_str("xabc", 1).unwrap()), Some((1, 4)));

        let reference = Regex::new("abc", "y").unwrap();
        for start in 0..=4 {
            assert_eq!(
                sticky.exec_str("xabc", start),
                reference.exec_str("xabc", start)
            );
        }
    }

    #[test]
    fn regex_jit_falls_back_reliably() {
        for (pattern, flags, inputs) in [
            ("(?<=a)b", "", &["ab", "b"][..]),
            ("(?=(a))a", "", &["a", "b"][..]),
            ("(a)\\1", "", &["aa", "ab"][..]),
            ("a*b", "", &["ab", "b"][..]),
            ("\\bword\\b", "", &["word", "sword"][..]),
            ("😀", "u", &["😀", "a"][..]),
            ("a", "i", &["a", "A"][..]),
            ("^a", "m", &["a", "x\na"][..]),
        ] {
            let mut regex = Regex::new(pattern, flags).unwrap();
            regex.set_jit_enabled(true);
            assert!(!regex.jit_ready(), "{pattern}");
            let reference = Regex::new(pattern, flags).unwrap();
            for input in inputs {
                let input = units(input);
                for start in 0..=input.len() {
                    assert_eq!(
                        regex.exec_from(&input, start),
                        reference.exec_from(&input, start),
                        "{pattern} start {start}"
                    );
                }
            }
            assert!(regex.jit_stats().fallbacks > 0, "{pattern}");
        }
    }

    #[test]
    fn regex_jit_matches_reference_on_eligible_corpus() {
        for (pattern, flags, inputs) in [
            ("abc", "", &["abc", "xabc", "ab", ""][..]),
            ("a?", "", &["", "a", "aa"][..]),
            ("a{2,4}", "", &["a", "aa", "aaa", "aaaa", "aaaaa"][..]),
            ("a{2,4}?", "", &["a", "aa", "aaa", "aaaa"][..]),
            ("[a-c]{2}", "", &["ab", "cd", "a", "abc"][..]),
            ("a.c", "", &["abc", "a\nc"][..]),
            ("^abc$", "", &["abc", "xabc", "abcx"][..]),
            ("[^a]b", "", &["bb", "ab", "cb"][..]),
            ("a|b", "", &["a", "b", "c", ""][..]),
            ("abc|abd", "", &["abc", "abd", "ab", "abe"][..]),
            ("a|bc", "", &["a", "bc", "b", "abc"][..]),
            ("a(?:b|c)", "", &["ab", "ac", "a", "ad"][..]),
            ("a?b", "", &["b", "ab", "aab", "ac"][..]),
            ("a{2,4}b", "", &["aab", "aaab", "aaaab", "ab", "aaaaab"][..]),
            ("a{0,2}b", "", &["b", "ab", "aab", "aaab"][..]),
            ("(?:ab)?c", "", &["c", "abc", "ab", "ababc"][..]),
            ("^a?$", "", &["", "a", "aa", "ba"][..]),
            ("a|b?", "", &["", "a", "b", "c"][..]),
            ("a(?:b|c)d", "", &["abd", "acd", "ad", "abcd"][..]),
            ("(?:a|bc){2}", "", &["aa", "abc", "bcbc", "a", "abcb"][..]),
            ("(?:ab|cd)e", "", &["abe", "cde", "ab", "ce"][..]),
            (
                "(?:a|b)(?:c|d)",
                "",
                &["ac", "ad", "bc", "bd", "a", "cd"][..],
            ),
        ] {
            let mut regex = Regex::new(pattern, flags).unwrap();
            regex.set_jit_enabled(true);
            assert!(regex.jit_ready(), "{pattern}");
            let reference = Regex::new(pattern, flags).unwrap();
            for input in inputs {
                let input = units(input);
                for start in 0..=input.len() {
                    assert_eq!(
                        regex.exec_from(&input, start),
                        reference.exec_from(&input, start),
                        "{pattern} start {start}"
                    );
                }
            }
        }
    }

    #[test]
    fn backtracking_work_and_stack_are_bounded() {
        let plan = jit_plan("a?b", "").unwrap();
        assert_eq!(
            plan.match_at(&units("b"), 0, 100).unwrap(),
            Outcome::Match(1)
        );
        // Choice, failed preferred atom, alternative atom.
        assert_eq!(plan.match_at(&units("b"), 0, 3).unwrap(), Outcome::Match(1));
        assert_eq!(
            plan.match_at(&units("b"), 0, 2).unwrap(),
            Outcome::Exhausted
        );
        assert_eq!(
            plan.match_at_with(&units("b"), 0, 100, 0).unwrap(),
            Outcome::StackExhausted
        );
        assert_eq!(
            plan.match_at_with(&units("b"), 0, 100, 1).unwrap(),
            Outcome::Match(1)
        );

        // Three `a`s need two live choices: the second optional copy is
        // pushed before the end-of-input failure unwinds it.
        let plan = jit_plan("a{2,4}", "").unwrap();
        assert_eq!(
            plan.match_at_with(&units("aaa"), 0, 100, 1).unwrap(),
            Outcome::StackExhausted
        );
        assert_eq!(
            plan.match_at_with(&units("aaa"), 0, 100, 2).unwrap(),
            Outcome::Match(3)
        );
    }

    #[test]
    fn jit_plans_expose_the_compiled_prefilter() {
        assert_eq!(
            jit_plan("abc", "").unwrap().summary().prefilter,
            PrefilterKind::Literal
        );
        assert_eq!(
            jit_plan("^abc", "").unwrap().summary().prefilter,
            PrefilterKind::Start
        );
        assert_eq!(
            jit_plan("a|b", "").unwrap().summary().prefilter,
            PrefilterKind::First
        );
        assert_eq!(
            jit_plan("[^a]", "").unwrap().summary().prefilter,
            PrefilterKind::None
        );
    }

    #[test]
    fn anchored_plans_do_not_scan() {
        let plan = jit_plan("^abc", "").unwrap();
        assert!(plan.summary().anchored_start);
        let result = plan.search(&units("xabc"), 1, 100, 64, false).unwrap();
        assert_eq!(result.outcome, SearchOutcome::NoMatch);
        assert_eq!(result.work, 0);

        let result = plan.search(&units("abc"), 0, 100, 64, false).unwrap();
        assert_eq!(result.outcome, SearchOutcome::Match { start: 0, end: 3 });
        assert_eq!(result.work, 4);

        // Alternation is not anchored unless every branch starts with `^`.
        let plan = jit_plan("^a|b", "").unwrap();
        assert!(!plan.summary().anchored_start);
    }

    #[test]
    fn regex_jit_reports_stack_limit() {
        let mut regex = Regex::new("a?b", "").unwrap();
        regex.set_jit_enabled(true);
        regex.set_limits(Limits {
            max_steps: 100,
            max_stack_depth: 0,
        });
        assert_eq!(regex.exec_str("b", 0), Err(MatchError::StackLimit));
        assert_eq!(regex.jit_stats().stack_exhausted, 1);

        regex.set_limits(Limits {
            max_steps: 100,
            max_stack_depth: 1,
        });
        regex.reset_jit_stats();
        assert_eq!(span(&regex.exec_str("b", 0).unwrap()), Some((0, 1)));
        assert_eq!(regex.jit_stats().stack_exhausted, 0);

        // An assertion frame and two body choices need three entries.
        let mut lookahead = Regex::new("(?=a{0,2}b)aab", "").unwrap();
        lookahead.set_jit_enabled(true);
        assert!(lookahead.jit_ready());
        lookahead.set_limits(Limits {
            max_steps: 1_000,
            max_stack_depth: 2,
        });
        assert_eq!(lookahead.exec_str("aab", 0), Err(MatchError::StackLimit));
        lookahead.set_limits(Limits {
            max_steps: 1_000,
            max_stack_depth: 3,
        });
        assert_eq!(span(&lookahead.exec_str("aab", 0).unwrap()), Some((0, 3)));
    }

    #[test]
    #[cfg_attr(
        not(target_os = "macos"),
        ignore = "requires clang with ARM64 Mach-O support and llvm-otool"
    )]
    fn apple_assembler_accepts_generated_words() {
        let patterns = [
            "abc",
            "a?b",
            "a{2,4}",
            "a{2,4}?",
            "(?:a|bc){2}",
            "a(?:b|c)d",
            "^a?$",
            "[a-c]{2}x",
            "a{0,2}b",
            "(a)(b)",
            "(a){2,3}",
            "(a|(b))c",
            "(?<x>a)(?<y>b)?",
            "(?=a|b)c",
            "(?!(?:a|b))c",
            "(?=a{0,2}b)a{2}b",
        ];
        let mut source = String::from(".text\n.global _yarr_jit_words\n_yarr_jit_words:\n");
        let mut expected = Vec::new();
        for pattern in patterns {
            let plan = jit_plan(pattern, "").unwrap_or_else(|| panic!("{pattern}"));
            for chunk in plan.code().chunks(4) {
                let word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                source.push_str(&format!(".long 0x{word:08x}\n"));
                expected.push(word);
            }
        }
        let directory = std::env::var_os("TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("jsc-rs-yarr-jit-as");
        let _ = std::fs::create_dir_all(&directory);
        let source_path = directory.join("words.s");
        let object_path = directory.join("words.o");
        std::fs::write(&source_path, source).unwrap();
        let status = std::process::Command::new("clang")
            .args(["-target", "arm64-apple-darwin", "-c", "-o"])
            .arg(&object_path)
            .arg(&source_path)
            .status()
            .unwrap();
        assert!(status.success(), "Apple assembler rejected generated words");
        let output = std::process::Command::new(if cfg!(target_os = "macos") {
            "otool"
        } else {
            "llvm-otool"
        })
        .args(["-s", "__TEXT", "__text"])
        .arg(&object_path)
        .output()
        .unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut actual = Vec::new();
        for line in stdout.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("Contents") || line.ends_with(':') {
                continue;
            }
            let mut fields = line.split_whitespace();
            let _address = fields.next();
            for field in fields {
                if field.len() == 8
                    && let Ok(word) = u32::from_str_radix(field, 16)
                {
                    actual.push(word);
                }
            }
        }
        assert_eq!(actual, expected);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn assertion_choices_stay_inside_the_assertion() {
        for (pattern, inputs) in [
            ("(?=a|ab)ab", &["ab", "a", "b", ""][..]),
            ("(?!a|ab)b", &["b", "ab", "bb", ""][..]),
            ("(?=a{0,2}b)a{2}b", &["aab", "ab", "aaab", "b"][..]),
            ("(?!a{0,2}b)a{2}c", &["aac", "aab", "ac", "c"][..]),
            ("(?=(?=a|b)a)a", &["a", "b", "ab", ""][..]),
            ("^(?=a|ab)ab$", &["ab", "a", "xab"][..]),
        ] {
            let plan = jit_plan(pattern, "").unwrap_or_else(|| panic!("eligible {pattern}"));
            let reference = Regex::new(pattern, "").unwrap();
            for input in inputs {
                let input = units(input);
                for start in 0..=input.len() {
                    let expected = reference.exec_from(&input, start).unwrap();
                    let actual = plan.search(&input, start, 100_000, 64, false).unwrap();
                    match (expected, &actual.outcome) {
                        (Some(matched), SearchOutcome::Match { start, end }) => {
                            assert_eq!((*start, *end), (matched.start, matched.end), "{pattern:?}");
                            assert_eq!(actual.captures, matched.captures, "{pattern:?}");
                        }
                        (None, SearchOutcome::NoMatch) => {}
                        (expected, actual) => {
                            panic!(
                                "{pattern:?} start {start}: expected {expected:?}, got {actual:?}"
                            )
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn randomized_capture_equivalence() {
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

        const ATOMS: &[&str] = &["a", "b", "[ab]", "."];
        const CHARS: &[&str] = &["a", "b", "c"];
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..160 {
            let mut pattern = String::new();
            let groups = 1 + rng.below(3);
            for _ in 0..groups {
                let atom = ATOMS[rng.below(ATOMS.len())];
                match rng.below(4) {
                    0 => pattern.push_str(&format!("({atom})?")),
                    1 => pattern.push_str(&format!("({atom}|{})", ATOMS[rng.below(ATOMS.len())])),
                    2 => pattern.push_str(&format!("({atom}){{1,2}}")),
                    _ => pattern.push_str(&format!("({atom})")),
                }
            }
            pattern.push_str(ATOMS[rng.below(ATOMS.len())]);
            let Some(plan) = jit_plan(&pattern, "") else {
                continue;
            };
            let reference = Regex::new(&pattern, "").unwrap();
            let mut input = String::new();
            for _ in 0..rng.below(5) {
                input.push_str(CHARS[rng.below(CHARS.len())]);
            }
            let input = units(&input);
            for start in 0..=input.len() {
                let expected = reference.exec_from(&input, start).unwrap();
                let actual = plan.search(&input, start, 100_000, 64, false).unwrap();
                match (&expected, &actual.outcome) {
                    (Some(expected), SearchOutcome::Match { start, end }) => {
                        assert_eq!(
                            (*start, *end),
                            (expected.start, expected.end),
                            "{pattern:?}"
                        );
                        assert_eq!(
                            actual.captures, expected.captures,
                            "{pattern:?} start {start}"
                        );
                    }
                    (None, SearchOutcome::NoMatch) => {}
                    (expected, actual) => {
                        panic!("{pattern:?} start {start}: expected {expected:?}, got {actual:?}")
                    }
                }
            }
        }
    }

    #[test]
    fn group_budget_is_explicit() {
        let supported = "(a)".repeat(16);
        let plan = jit_plan(&supported, "").unwrap();
        assert_eq!(plan.summary().group_count, 16);
        assert_eq!(plan.summary().choice_entry_bytes, 16 + 17 * 8);
        let input = units(&"a".repeat(16));
        let result = plan.search(&input, 0, 100_000, 64, false).unwrap();
        assert_eq!(result.outcome, SearchOutcome::Match { start: 0, end: 16 });
        assert_eq!(result.captures.len(), 17);

        let refused = "(a)".repeat(17);
        assert!(jit_plan(&refused, "").is_none());
    }

    #[test]
    fn jit_and_bytecode_agree_on_shared_corpus() {
        let cases: &[(&str, &[&str])] = &[
            ("(a)b", &["ab", "a", "xab", ""]),
            ("(a|b)c", &["ac", "bc", "c", "xbc"]),
            ("(a)?b", &["b", "ab", "aab", "a"]),
            ("a{2,4}b", &["aab", "aaaab", "ab", "aaaaab"]),
            ("(?=a|b)c", &["c", "ac", "bc", "a"]),
            ("(?!(?:a|b))c", &["c", "ac", "bc", "cc"]),
            ("(a){2,3}", &["aa", "aaa", "a", "aaaa"]),
        ];
        for (pattern, inputs) in cases {
            let mut jit = Regex::new(pattern, "").unwrap();
            jit.set_bytecode_enabled(true);
            jit.set_jit_enabled(true);
            assert!(jit.jit_ready(), "{pattern}");

            let mut bytecode = Regex::new(pattern, "").unwrap();
            bytecode.set_bytecode_enabled(true);
            assert!(bytecode.bytecode_ready(), "{pattern}");

            for input in *inputs {
                let input = units(input);
                for start in 0..=input.len() {
                    assert_eq!(
                        jit.exec_from(&input, start),
                        bytecode.exec_from(&input, start),
                        "{pattern} start {start}"
                    );
                }
            }
        }
    }

    #[test]
    fn sticky_captures_match_the_reference_engine() {
        for (pattern, input) in [
            ("(a)?b", "ab"),
            ("(a|b)c", "xbc"),
            ("(a)(b)", "xab"),
            ("(a){2,3}", "aaa"),
            ("(a|(b))c", "bc"),
        ] {
            let mut jit = Regex::new(pattern, "y").unwrap();
            jit.set_jit_enabled(true);
            assert!(jit.jit_ready(), "{pattern}");
            let reference = Regex::new(pattern, "y").unwrap();
            let input = units(input);
            for start in 0..=input.len() {
                assert_eq!(
                    jit.exec_from(&input, start),
                    reference.exec_from(&input, start),
                    "{pattern} start {start}"
                );
            }
        }
    }

    #[test]
    fn capture_exec_uses_last_index_selection() {
        for flags in ["g", "y"] {
            let mut jit = Regex::new("(a)b", flags).unwrap();
            jit.set_jit_enabled(true);
            assert!(jit.jit_ready());
            let reference = Regex::new("(a)b", flags).unwrap();
            let input = units("xabxab");
            for last_index in 0..=input.len() + 1 {
                assert_eq!(
                    jit.exec(&input, last_index),
                    reference.exec(&input, last_index),
                    "{flags} lastIndex {last_index}"
                );
            }
        }
    }

    #[test]
    fn known_encodings_round_trip() {
        for word in [
            encode_movz32(6, 0xabcd),
            encode_movn64(0, 0),
            encode_add_imm64(2, 2, 1),
            encode_sub_imm64(3, 3, 1),
            encode_add_reg64(4, 2, 2),
            encode_subs_reg64(31, 2, 1),
            encode_subs_reg32(31, 5, 6),
            encode_mov_reg64(0, 2),
            encode_cbz64(3, 4),
            encode_cbnz64(2, 4),
            encode_b(7),
            encode_b_cond(Condition::Ne, (-3i32) as u32),
            encode_ldrh_reg(5, 0, 4),
            encode_str64(9, 6, 0),
            encode_ldr64(2, 6, 8),
            encode_adr(9),
            encode_br(9),
            encode_sub_imm64(6, 6, 16),
            encode_movn32(8, 0),
            encode_str32(2, 7, 8),
            encode_ldr32(10, 7, 8),
            0xD65F_03C0,
        ] {
            assert!(decode(word).is_some(), "{word:#010x}");
        }
        assert_eq!(
            decode(encode_movn64(0, 0)),
            Some(Decoded::Movn {
                sf: true,
                register: 0,
                value: 0
            })
        );
        assert_eq!(
            decode(encode_ldrh_reg(5, 0, 4)),
            Some(Decoded::LoadHalfReg {
                destination: 5,
                base: 0,
                index: 4
            })
        );
        assert_eq!(
            decode(encode_str64(9, 6, 16)),
            Some(Decoded::Str64 {
                source: 9,
                base: 6,
                offset: 16
            })
        );
        assert_eq!(
            decode(encode_ldr64(2, 6, 8)),
            Some(Decoded::Ldr64 {
                destination: 2,
                base: 6,
                offset: 8
            })
        );
        assert_eq!(decode(encode_br(9)), Some(Decoded::Br { register: 9 }));
        assert!(matches!(
            decode(encode_adr(9)),
            Some(Decoded::Adr { register: 9, .. })
        ));
    }

    #[test]
    fn literals_and_prefixes_match_the_reference_engine() {
        for (pattern, inputs) in [
            ("abc", &["abc", "xabc", "ab", ""][..]),
            ("a{3}", &["aaa", "aa", "aaaa"][..]),
            ("[a-c]{2}", &["ab", "cd", "a", "abc"][..]),
            ("[^a]b", &["bb", "ab", "cb"][..]),
            ("a.c", &["abc", "a\nc"][..]),
            ("^abc$", &["abc", "xabc", "abcx"][..]),
            ("", &["", "a"][..]),
            ("a{0}", &["", "a"][..]),
            ("a{2}b", &["aab", "ab", "aabb"][..]),
            ("[a-c]{2}x", &["abx", "acx", "ax", "ab"][..]),
            ("a?", &["", "a", "aa"][..]),
            ("a??", &["", "a", "aa"][..]),
            ("ab?", &["a", "ab", "abb"][..]),
            ("a{2,4}", &["a", "aa", "aaa", "aaaa", "aaaaa"][..]),
            ("a{2,4}?", &["a", "aa", "aaa", "aaaa", "aaaaa"][..]),
            ("(?:ab)?", &["", "ab", "a", "abab"][..]),
            ("[a-c]{0,2}", &["", "a", "abc", "d"][..]),
            ("a|b", &["a", "b", "c", ""][..]),
            ("abc|abd", &["abc", "abd", "ab", "abe"][..]),
            ("a|bc", &["a", "bc", "b", "abc"][..]),
            ("ab|ac", &["ab", "ac", "a", "abc"][..]),
            ("[a-c]|xy", &["a", "xy", "d", "x"][..]),
        ] {
            let plan = jit_plan(pattern, "").unwrap_or_else(|| panic!("eligible {pattern}"));
            let reference = Regex::new(pattern, "").unwrap();
            for input in inputs {
                let input = units(input);
                for start in 0..=input.len() {
                    let expected = reference.exec_from(&input, start).unwrap();
                    let expected = expected.filter(|matched| matched.start == start);
                    let actual = plan.match_at(&input, start, 10_000).unwrap();
                    match (expected, actual) {
                        (Some(matched), Outcome::Match(end)) => assert_eq!(end, matched.end),
                        (None, Outcome::NoMatch) => {}
                        (expected, actual) => {
                            panic!(
                                "{pattern:?} start {start}: expected {expected:?}, got {actual:?}"
                            )
                        }
                    }
                }
            }
        }
        let plan = jit_plan("abc", "").unwrap();
        assert_eq!(plan.prefix(), &[b'a' as u16, b'b' as u16, b'c' as u16]);
        let plan = jit_plan("^ab", "").unwrap();
        assert_eq!(plan.prefix(), &[b'a' as u16, b'b' as u16]);
        let plan = jit_plan("a(?:b|c)", "").unwrap();
        assert_eq!(plan.prefix(), &[b'a' as u16]);
    }

    #[test]
    fn relocations_are_resolved_and_deterministic() {
        assert!(jit_plan("a{2}|b", "").is_some());
        let first = jit_plan("a{2}|b", "").unwrap();
        let second = jit_plan("a{2}|b", "").unwrap();
        assert_eq!(first.code(), second.code());
        assert!(!first.relocations().is_empty());
        for relocation in first.relocations() {
            assert_eq!(relocation.offset % 4, 0);
            assert_eq!(relocation.target % 4, 0);
            assert!(relocation.target < first.code().len());
        }
    }

    #[test]
    fn unsafe_constructs_fall_back() {
        for pattern in ["(?<=a)b", "(?=(a))a", "(a)\\1", "a*", "a*b", "\\bword\\b"] {
            assert!(jit_plan(pattern, "").is_none(), "{pattern}");
        }
        for pattern in [
            "(a)",
            "(a)(b)",
            "(a(b))",
            "(a|b)c",
            "(a)?b",
            "(a){2,3}",
            "(a{2,4})b",
            "(a|(b))c",
            "(?=a)a",
            "(?!a)b",
            "(?=ab)abc",
            "(?=a|b)c",
            "(?=a?)b",
            "^(?=a)a",
            "(?=(?=a)a)a",
            "(?!(?:a|b))c",
            "a?b",
            "a{2,4}b",
            "a{0,2}b",
            "(?:ab)?c",
            "^a?$",
            "a|",
            "a|b?",
            "a(?:b|c)d",
            "(?:a|bc){2}",
        ] {
            assert!(jit_plan(pattern, "").is_some(), "{pattern}");
        }
        assert!(jit_plan("a", "i").is_none());
        assert!(jit_plan("a", "u").is_none());
        assert!(jit_plan("😀", "u").is_none());
        assert!(jit_plan("^a", "m").is_none());
        assert!(jit_plan("a{2}", "").is_some());
        assert!(jit_plan("a?", "").is_some());
        assert!(jit_plan("a{2,4}", "").is_some());
        assert!(jit_plan("a{2,4}?", "").is_some());
        assert!(jit_plan("a|b", "").is_some());
        assert!(jit_plan("abc|abd", "").is_some());
    }

    #[test]
    fn work_limits_are_explicit() {
        let plan = jit_plan("aaaa", "").unwrap();
        let input = units("aaaa");
        assert_eq!(plan.work_per_attempt(), 4);
        assert_eq!(plan.match_at(&input, 0, 4).unwrap(), Outcome::Match(4));
        assert_eq!(plan.match_at(&input, 0, 3).unwrap(), Outcome::Exhausted);
        assert_eq!(plan.match_at(&input, 0, 0).unwrap(), Outcome::Exhausted);
        assert_eq!(plan.match_at(&input, 0, 100).unwrap(), Outcome::Match(4));
        assert_eq!(
            plan.match_at(&units("aa"), 0, 100).unwrap(),
            Outcome::NoMatch
        );

        let plan = jit_plan("a{2,4}", "").unwrap();
        // Two mandatory atoms and two optional choice points.
        assert_eq!(plan.work_per_attempt(), 6);
        assert_eq!(
            plan.match_at(&units("aaa"), 0, 6).unwrap(),
            Outcome::Match(3)
        );
        assert_eq!(
            plan.match_at(&units("aaa"), 0, 5).unwrap(),
            Outcome::Exhausted
        );
    }

    #[test]
    fn search_uses_prefixes_and_shared_work() {
        let abc_plan = jit_plan("abc", "").unwrap();
        let result = abc_plan
            .search(&units("aaaaabc"), 0, 100, 64, false)
            .unwrap();
        assert_eq!(result.outcome, SearchOutcome::Match { start: 4, end: 7 });
        // The literal prefilter rejects four starts without running the
        // matcher, then charges one candidate and three atoms.
        assert_eq!(result.work, 8);
        assert_eq!(result.prefilter_work, 4);
        assert_eq!(result.prefilter_candidates, 1);

        let result = abc_plan
            .search(&units("xxxxabc"), 0, 100, 64, false)
            .unwrap();
        assert_eq!(result.outcome, SearchOutcome::Match { start: 4, end: 7 });
        // Four first-unit misses, one candidate and three atoms.
        assert_eq!(result.work, 8);
        assert_eq!(result.prefilter_work, 4);
        assert_eq!(result.prefilter_candidates, 1);
        assert_eq!(
            abc_plan
                .search(&units("aaaaabc"), 5, 100, 64, false)
                .unwrap()
                .outcome,
            SearchOutcome::NoMatch
        );
        assert_eq!(
            abc_plan
                .search(&units("abc"), 0, 0, 64, false)
                .unwrap()
                .outcome,
            SearchOutcome::Exhausted
        );

        let non_x = jit_plan("[^x]", "").unwrap();
        assert_eq!(
            non_x
                .search(&units("xxxxa"), 0, 3, 64, false)
                .unwrap()
                .outcome,
            SearchOutcome::Exhausted
        );
        assert_eq!(
            non_x
                .search(&units("xxxxa"), 0, 10, 64, false)
                .unwrap()
                .outcome,
            SearchOutcome::Match { start: 4, end: 5 }
        );

        let reference = Regex::new("abc", "").unwrap();
        for input in ["abc", "xabc", "aaaaabc", "ab", ""] {
            let input = units(input);
            for start in 0..=input.len() {
                let expected = reference.exec_from(&input, start).unwrap();
                let expected = expected.map(|matched| SearchOutcome::Match {
                    start: matched.start,
                    end: matched.end,
                });
                let expected = expected.unwrap_or(SearchOutcome::NoMatch);
                assert_eq!(
                    abc_plan
                        .search(&input, start, 10_000, 64, false)
                        .unwrap()
                        .outcome,
                    expected
                );
            }
        }
    }

    #[test]
    fn classes_cover_ranges_negation_and_dotall() {
        let plan = jit_plan("[a-c]", "").unwrap();
        assert_eq!(
            plan.match_at(&units("b"), 0, 10).unwrap(),
            Outcome::Match(1)
        );
        assert_eq!(plan.match_at(&units("d"), 0, 10).unwrap(), Outcome::NoMatch);
        let plan = jit_plan("[^a]", "").unwrap();
        assert_eq!(
            plan.match_at(&units("b"), 0, 10).unwrap(),
            Outcome::Match(1)
        );
        assert_eq!(plan.match_at(&units("a"), 0, 10).unwrap(), Outcome::NoMatch);
        let plan = jit_plan(".", "").unwrap();
        assert_eq!(
            plan.match_at(&units("\n"), 0, 10).unwrap(),
            Outcome::NoMatch
        );
        let plan = jit_plan(".", "s").unwrap();
        assert_eq!(
            plan.match_at(&units("\n"), 0, 10).unwrap(),
            Outcome::Match(1)
        );
    }
}
