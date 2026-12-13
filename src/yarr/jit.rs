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
//! This module turns a straight-line [`super::bytecode::Program`] into ARM64
//! instruction bytes, records label relocations, and provides a small decoder
//! and simulator so the generated code can be differentially checked against
//! the reference matcher without creating executable memory, an entry thunk or
//! any `unsafe` code. It is deliberately separate from the Baseline JIT.
//!
//! Eligible patterns contain only literals, `.`, simple non-Unicode
//! character classes, `^`, `$` and fixed-count quantifiers (which the bytecode
//! compiler already unrolls). Captures, alternation, assertions,
//! backreferences, optional or unbounded quantifiers, Unicode code-point
//! matching, ignore-case and multiline anchors fall back by returning `None`.
//!
//! The generated function contract is:
//!
//! ```text
//! x0 = input base (UTF-16 code units)
//! x1 = input length in code units
//! x2 = start position
//! x3 = remaining work units
//! return x0 = end position, -1 no match, -2 work exhausted
//! ```
//!
//! Each literal, `.` or class atom consumes one work unit. Bounds checks keep
//! loads inside the input; relocations resolve every branch to a concrete
//! instruction offset.
//!
//! The planner is not yet wired into execution: it is compiled and checked by
//! the simulator, so its public surface is intentionally unused outside tests.
#![allow(dead_code)]

use super::{Regex, bytecode};

/// Virtual input address used by the simulator. No host pointer is involved.
pub(super) const SIM_INPUT_BASE: u64 = 0x1000_0000;

/// Maximum generated instruction words before falling back.
const MAX_JIT_WORDS: usize = 100_000;

/// Result of running a plan in the simulator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Match(usize),
    NoMatch,
    Exhausted,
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
}

impl Plan {
    pub(super) fn code(&self) -> &[u8] {
        &self.code
    }

    pub(super) fn relocations(&self) -> &[Relocation] {
        &self.relocations
    }

    pub(super) fn prefix(&self) -> &[u16] {
        &self.prefix
    }

    pub(super) fn work_per_attempt(&self) -> u64 {
        self.work_per_attempt
    }

    /// Execute the generated bytes in the bounded simulator.
    pub(super) fn match_at(
        &self,
        input: &[u16],
        start: usize,
        work_limit: u64,
    ) -> Result<Outcome, SimError> {
        if start > input.len() {
            return Ok(Outcome::NoMatch);
        }
        simulate(&self.code, input, start, work_limit).map(|(outcome, _)| outcome)
    }
}

/// Compile `regex` into an ARM64 plan, or return `None` when the pattern is not
/// eligible or the bounded IR cannot be produced.
pub(super) fn compile(regex: &Regex) -> Option<Plan> {
    let program = bytecode::compile(&regex.program)?;
    compile_program(&program)
}

fn compile_program(program: &bytecode::Program) -> Option<Plan> {
    if program.flags.unicode
        || program.flags.ignore_case
        || program.flags.multiline
        || program.group_count != 0
    {
        return None;
    }
    let mut prefix = Vec::new();
    let mut work = 0u64;
    let mut in_prefix = true;
    for instruction in &program.code {
        match instruction {
            bytecode::Instr::Char(ch) if *ch <= 0xffff => {
                if in_prefix {
                    prefix.push(*ch as u16);
                }
                work += 1;
            }
            bytecode::Instr::Char(_) => return None,
            bytecode::Instr::Any | bytecode::Instr::Class(_) => {
                in_prefix = false;
                work += 1;
            }
            bytecode::Instr::Start if prefix.is_empty() => {}
            bytecode::Instr::Start | bytecode::Instr::End | bytecode::Instr::Match => {
                in_prefix = false;
            }
            bytecode::Instr::SaveStart(_)
            | bytecode::Instr::SaveEnd(_)
            | bytecode::Instr::Clear { .. }
            | bytecode::Instr::Assert { .. }
            | bytecode::Instr::BackRef(_)
            | bytecode::Instr::Split { .. }
            | bytecode::Instr::Jump(_)
            | bytecode::Instr::WordBoundary(_) => return None,
        }
    }

    let mut assembler = Assembler::default();
    let fail = assembler.new_label();
    let exhausted = assembler.new_label();
    for instruction in &program.code {
        match instruction {
            bytecode::Instr::Char(ch) => {
                assembler.charge(exhausted);
                assembler.bounds_check(fail);
                assembler.load_code_unit();
                assembler.load_immediate32(6, *ch as u16);
                assembler.compare32(5, 6);
                assembler.branch_cond(fail, Condition::Ne);
                assembler.advance();
            }
            bytecode::Instr::Any => {
                assembler.charge(exhausted);
                assembler.bounds_check(fail);
                assembler.load_code_unit();
                if !program.flags.dot_all {
                    for newline in [0x000a, 0x000d, 0x2028, 0x2029] {
                        assembler.load_immediate32(6, newline);
                        assembler.compare32(5, 6);
                        assembler.branch_cond(fail, Condition::Eq);
                    }
                }
                assembler.advance();
            }
            bytecode::Instr::Class(class) => {
                assembler.charge(exhausted);
                assembler.bounds_check(fail);
                assembler.load_code_unit();
                let matched = assembler.new_label();
                if class.ranges.is_empty() {
                    if !class.negated {
                        assembler.branch(fail);
                    } else {
                        assembler.advance();
                    }
                    continue;
                }
                for &(lo, hi) in &class.ranges {
                    if lo > 0xffff || hi > 0xffff {
                        return None;
                    }
                    let next = assembler.new_label();
                    assembler.load_immediate32(6, lo as u16);
                    assembler.compare32(5, 6);
                    assembler.branch_cond(next, Condition::Lo);
                    assembler.load_immediate32(6, hi as u16);
                    assembler.compare32(5, 6);
                    assembler.branch_cond(next, Condition::Hi);
                    if class.negated {
                        assembler.branch(fail);
                    } else {
                        assembler.branch(matched);
                    }
                    assembler.bind(next);
                }
                if class.negated {
                    assembler.advance();
                } else {
                    assembler.branch(fail);
                }
                assembler.bind(matched);
                if !class.negated {
                    assembler.advance();
                }
            }
            bytecode::Instr::Start => assembler.branch_cond_nonzero(2, fail),
            bytecode::Instr::End => {
                assembler.compare64(2, 1);
                assembler.branch_cond(fail, Condition::Ne);
            }
            bytecode::Instr::Match => {
                assembler.move_register(0, 2);
                assembler.ret();
            }
            _ => return None,
        }
    }
    // The IR always ends with Match; the fallthrough is unreachable but kept
    // explicit for a deterministic fail path.
    assembler.branch(fail);

    assembler.bind(fail);
    assembler.load_negative_return(0);
    assembler.ret();
    assembler.bind(exhausted);
    assembler.load_negative_return(1);
    assembler.ret();

    let (code, relocations) = assembler.finish()?;
    Some(Plan {
        code,
        relocations,
        prefix,
        work_per_attempt: work,
    })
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
        self.emit(encode_add_reg64(4, 2, 2));
        self.emit(encode_ldrh_reg(5, 0, 4));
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

fn simulate(
    code: &[u8],
    input: &[u16],
    start: usize,
    work_limit: u64,
) -> Result<(Outcome, u64), SimError> {
    let mut registers = [0u64; 8];
    registers[0] = SIM_INPUT_BASE;
    registers[1] = input.len() as u64;
    registers[2] = start as u64;
    registers[3] = work_limit;
    let mut last_compare = (0u64, 0u64);
    let mut pc = 0usize;
    let mut executed = 0usize;
    loop {
        if pc + 4 > code.len() {
            return Err(SimError::Pc);
        }
        executed += 1;
        if executed > 100_000 {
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
                let relative = address
                    .checked_sub(SIM_INPUT_BASE)
                    .ok_or(SimError::Memory)?;
                let index = usize::try_from(relative / 2).map_err(|_| SimError::Memory)?;
                let value = *input.get(index).ok_or(SimError::Memory)?;
                registers[destination as usize] = u64::from(value);
            }
            Decoded::Ret => {
                let outcome = match registers[0] as i64 {
                    -1 => Outcome::NoMatch,
                    -2 => Outcome::Exhausted,
                    end if end >= 0 => Outcome::Match(end as usize),
                    _ => return Err(SimError::Memory),
                };
                let used = work_limit.saturating_sub(registers[3]);
                return Ok((outcome, used));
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
    use super::*;

    fn jit_plan(pattern: &str, flags: &str) -> Option<Plan> {
        let regex = Regex::new(pattern, flags).expect("pattern compiles");
        compile(&regex)
    }

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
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
        ] {
            let plan = jit_plan(pattern, "").expect("eligible");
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
    }

    #[test]
    fn relocations_are_resolved_and_deterministic() {
        assert!(jit_plan("a{2}|b", "").is_none());
        let first = jit_plan("a{2}", "").unwrap();
        let second = jit_plan("a{2}", "").unwrap();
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
        for pattern in ["a?b", "(a)", "(?=a)a", "(a)\\1", "a|b", "a*", "\\bword\\b"] {
            assert!(jit_plan(pattern, "").is_none(), "{pattern}");
        }
        assert!(jit_plan("a", "i").is_none());
        assert!(jit_plan("a", "u").is_none());
        assert!(jit_plan("😀", "u").is_none());
        assert!(jit_plan("^a", "m").is_none());
        assert!(jit_plan("a{2}", "").is_some());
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
