// SPDX-License-Identifier: BSD-3-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in the
// repository's LICENSE file. This module provides an independent, bounded
// decoder for the checked ARM64 subset emitted by `jit_codegen`. It adapts the
// decoding and execution shape of WebKit's ARM64 assembler and Yarr JIT, but
// remains subject to the upstream terms reproduced below.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/assembler/ARM64Assembler.h
//   Source/JavaScriptCore/yarr/YarrJIT.cpp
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

//! Independent bounded decoder for the checked code-generation subset.
//!
//! The decoder knows nothing about the parsed pattern. It consumes the
//! generated instruction bytes, enforces a fixed instruction ceiling, and
//! executes the small ARM64 subset with a virtual subject address. It also
//! models the bounded choice stack, repeat contexts and capture region, so
//! decoded execution can exercise alternation, bounded and unbounded repeats,
//! word boundaries, multiline anchors and capture rollback without any
//! executable mapping.

use super::CaptureSlot;
use super::jit_codegen::{SUBJECT_BASE, UnitWidth};

/// Maximum decoded instructions before the decoder refuses to continue.
const MAX_INSTRUCTIONS: usize = 1_000_000;

/// Virtual choice-stack address used by the decoder.
const STACK_BASE: u64 = 0x2000_0000;
/// Virtual capture address used by the decoder.
const CAPTURE_BASE: u64 = 0x3000_0000;
/// Virtual code address used for `ADR` and `BR`.
const CODE_BASE: u64 = 0x4000_0000;

/// Default stack capacity for direct decoder tests.
#[cfg(test)]
const DEFAULT_STACK_CAPACITY: usize = 64 * 16;

/// A subject representation understood by the decoder.
#[derive(Clone, Copy)]
pub(super) enum Subject<'a> {
    Utf16(&'a [u16]),
    Latin1(&'a [u8]),
}

impl Subject<'_> {
    fn len(self) -> usize {
        match self {
            Self::Utf16(units) => units.len(),
            Self::Latin1(bytes) => bytes.len(),
        }
    }
}

/// The outcome of one generated-function invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Match(usize),
    NoMatch,
    Exhausted,
    StackExhausted,
}

/// The outcome plus the work and stack used by the generated code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Execution {
    pub(super) outcome: Outcome,
    pub(super) work: u64,
    pub(super) stack_used: usize,
    pub(super) captures: Vec<CaptureSlot>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DecodeError {
    Truncated,
    UnknownInstruction,
    Memory,
    Pc,
    InstructionLimit,
    WidthMismatch,
}

/// Execution options that are independent of the generated pattern.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Options {
    pub(super) width: UnitWidth,
    pub(super) group_count: usize,
    pub(super) stack_capacity: usize,
}

/// Execute `bytes` with the default no-capture stack configuration.
#[cfg(test)]
pub(super) fn execute(
    bytes: &[u8],
    width: UnitWidth,
    subject: Subject<'_>,
    start: usize,
    work_limit: u64,
) -> Result<Execution, DecodeError> {
    execute_with_options(
        bytes,
        Options {
            width,
            group_count: 0,
            stack_capacity: DEFAULT_STACK_CAPACITY,
        },
        subject,
        start,
        work_limit,
    )
}

/// Execute `bytes` against `subject` starting at `start`.
pub(super) fn execute_with_options(
    bytes: &[u8],
    options: Options,
    subject: Subject<'_>,
    start: usize,
    work_limit: u64,
) -> Result<Execution, DecodeError> {
    match (options.width, subject) {
        (UnitWidth::Utf16, Subject::Utf16(_)) | (UnitWidth::Latin1, Subject::Latin1(_)) => {}
        _ => return Err(DecodeError::WidthMismatch),
    }
    let capture_bytes = (options.group_count + 1) * 8;
    let mut registers = [0u64; 17];
    registers[0] = SUBJECT_BASE;
    registers[1] = subject.len() as u64;
    registers[2] = start as u64;
    registers[3] = work_limit;
    registers[7] = CAPTURE_BASE;
    registers[8] = STACK_BASE;
    registers[9] = STACK_BASE.saturating_add(options.stack_capacity as u64);
    registers[10] = STACK_BASE;
    let mut memory = Memory::new(subject, options.stack_capacity, capture_bytes);
    let mut last_compare = (0u64, 0u64);
    let mut pc = 0usize;
    let mut executed = 0usize;
    let mut max_stack_used = 0usize;
    loop {
        if pc + 4 > bytes.len() {
            return Err(DecodeError::Truncated);
        }
        executed += 1;
        if executed > MAX_INSTRUCTIONS {
            return Err(DecodeError::InstructionLimit);
        }
        let word = u32::from_le_bytes([bytes[pc], bytes[pc + 1], bytes[pc + 2], bytes[pc + 3]]);
        let instruction = decode(word).ok_or(DecodeError::UnknownInstruction)?;
        pc += 4;
        max_stack_used = max_stack_used.max(registers[10].saturating_sub(STACK_BASE) as usize);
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
            Decoded::SubReg {
                destination,
                left,
                right,
            } => {
                registers[destination as usize] =
                    registers[left as usize].wrapping_sub(registers[right as usize]);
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
            Decoded::CmpImm32 { left, immediate } => {
                last_compare = (registers[left as usize] & 0xffff_ffff, u64::from(immediate));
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
                let value = memory.load_half(address)?;
                registers[destination as usize] = value;
            }
            Decoded::LoadByteReg {
                destination,
                base,
                index,
            } => {
                let address = registers[base as usize].wrapping_add(registers[index as usize]);
                let value = memory.load_byte(address)?;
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
                let address = CODE_BASE.wrapping_add((pc as i64 - 4 + displacement as i64) as u64);
                registers[register as usize] = address;
            }
            Decoded::Br { register } => {
                let address = registers[register as usize];
                let relative = address.checked_sub(CODE_BASE).ok_or(DecodeError::Pc)?;
                if relative % 4 != 0 || relative as usize >= bytes.len() {
                    return Err(DecodeError::Pc);
                }
                pc = relative as usize;
            }
            Decoded::Ret => {
                let outcome = match registers[0] as i64 {
                    -1 => Outcome::NoMatch,
                    -2 => Outcome::Exhausted,
                    -3 => Outcome::StackExhausted,
                    end if end >= 0 => Outcome::Match(end as usize),
                    _ => return Err(DecodeError::Memory),
                };
                let work = work_limit.saturating_sub(registers[3]);
                let mut captures = vec![None; options.group_count + 1];
                if let Outcome::Match(end) = outcome {
                    captures[0] = Some((start, end));
                    for (index, capture) in captures.iter_mut().enumerate().skip(1) {
                        let offset = (index * 8) as u64;
                        let start_slot = memory.load(CAPTURE_BASE + offset, 4)?;
                        let end_slot = memory.load(CAPTURE_BASE + offset + 4, 4)?;
                        if start_slot != u64::from(u32::MAX) && end_slot != u64::from(u32::MAX) {
                            *capture = Some((start_slot as usize, end_slot as usize));
                        }
                    }
                }
                return Ok(Execution {
                    outcome,
                    work,
                    stack_used: max_stack_used,
                    captures,
                });
            }
        }
    }
}

struct Memory<'a> {
    subject: Subject<'a>,
    stack: Vec<u8>,
    stack_capacity: usize,
    captures: Vec<u8>,
}

impl<'a> Memory<'a> {
    fn new(subject: Subject<'a>, stack_capacity: usize, capture_bytes: usize) -> Self {
        Self {
            subject,
            stack: Vec::new(),
            stack_capacity,
            captures: vec![0xff; capture_bytes],
        }
    }

    fn load_half(&self, address: u64) -> Result<u64, DecodeError> {
        let Subject::Utf16(units) = self.subject else {
            return Err(DecodeError::WidthMismatch);
        };
        let relative = address
            .checked_sub(SUBJECT_BASE)
            .ok_or(DecodeError::Memory)?;
        if relative % 2 != 0 {
            return Err(DecodeError::Memory);
        }
        let unit = usize::try_from(relative / 2).map_err(|_| DecodeError::Memory)?;
        let value = *units.get(unit).ok_or(DecodeError::Memory)?;
        Ok(u64::from(value))
    }

    fn load_byte(&self, address: u64) -> Result<u64, DecodeError> {
        let Subject::Latin1(bytes) = self.subject else {
            return Err(DecodeError::WidthMismatch);
        };
        let relative = address
            .checked_sub(SUBJECT_BASE)
            .ok_or(DecodeError::Memory)?;
        let byte = usize::try_from(relative).map_err(|_| DecodeError::Memory)?;
        let value = *bytes.get(byte).ok_or(DecodeError::Memory)?;
        Ok(u64::from(value))
    }

    fn load(&self, address: u64, bytes: usize) -> Result<u64, DecodeError> {
        let end = address
            .checked_add(bytes as u64)
            .ok_or(DecodeError::Memory)?;
        let stack_end = STACK_BASE.saturating_add(self.stack_capacity as u64);
        if address >= STACK_BASE && end <= stack_end {
            let offset = (address - STACK_BASE) as usize;
            let slice = self
                .stack
                .get(offset..offset + bytes)
                .ok_or(DecodeError::Memory)?;
            return Ok(read_le(slice));
        }
        let capture_end = CAPTURE_BASE.saturating_add(self.captures.len() as u64);
        if address >= CAPTURE_BASE && end <= capture_end {
            let offset = (address - CAPTURE_BASE) as usize;
            let slice = self
                .captures
                .get(offset..offset + bytes)
                .ok_or(DecodeError::Memory)?;
            return Ok(read_le(slice));
        }
        Err(DecodeError::Memory)
    }

    fn store(&mut self, address: u64, bytes: usize, value: u64) -> Result<(), DecodeError> {
        let end = address
            .checked_add(bytes as u64)
            .ok_or(DecodeError::Memory)?;
        let stack_end = STACK_BASE.saturating_add(self.stack_capacity as u64);
        if address >= STACK_BASE && end <= stack_end {
            let offset = (address - STACK_BASE) as usize;
            let target = offset + bytes;
            if target > self.stack.len() {
                self.stack.resize(target, 0);
            }
            write_le(&mut self.stack[offset..target], value, bytes);
            return Ok(());
        }
        let capture_end = CAPTURE_BASE.saturating_add(self.captures.len() as u64);
        if address >= CAPTURE_BASE && end <= capture_end {
            let offset = (address - CAPTURE_BASE) as usize;
            write_le(&mut self.captures[offset..offset + bytes], value, bytes);
            return Ok(());
        }
        Err(DecodeError::Memory)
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Condition {
    Eq = 0,
    Ne = 1,
    Hs = 2,
    Lo = 3,
    Hi = 8,
    Ls = 9,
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
    SubReg {
        destination: u32,
        left: u32,
        right: u32,
    },
    CmpReg64 {
        left: u32,
        right: u32,
    },
    CmpReg32 {
        left: u32,
        right: u32,
    },
    CmpImm32 {
        left: u32,
        immediate: u32,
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
    LoadByteReg {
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
    if word & 0xFF20_0000 == 0xCB00_0000 {
        return Some(Decoded::SubReg {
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
    if word & 0xFF00_0000 == 0x7100_0000 && word & 31 == 31 {
        return Some(Decoded::CmpImm32 {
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
            9 => Condition::Ls,
            _ => return None,
        };
        return Some(Decoded::BranchCond {
            condition,
            displacement: sign_extend(((word >> 5) & 0x7ffff) as i32, 19),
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
    if word & 0xFFE0_0C00 == 0x7860_0000 && (word >> 13) & 7 == 3 && (word >> 12) & 1 == 0 {
        return Some(Decoded::LoadHalfReg {
            destination: word & 31,
            base: (word >> 5) & 31,
            index: (word >> 16) & 31,
        });
    }
    if word & 0xFFE0_0C00 == 0x3860_0000 && (word >> 13) & 7 == 3 && (word >> 12) & 1 == 0 {
        return Some(Decoded::LoadByteReg {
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

fn branch_target(pc: usize, displacement: i32) -> Result<usize, DecodeError> {
    let target = pc as isize - 4 + displacement as isize * 4;
    if target < 0 {
        return Err(DecodeError::Pc);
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
        Condition::Ls => compare.0 <= compare.1,
    }
}

#[cfg(test)]
mod tests {
    use super::super::jit_codegen::{self, UnitWidth};
    use super::super::{Flags, Regex};
    use super::*;

    fn code(pattern: &str, width: UnitWidth) -> Vec<u8> {
        let regex = Regex::new(pattern, "").expect("pattern compiles");
        jit_codegen::compile(&regex.program, width)
            .expect("pattern is supported")
            .bytes()
            .to_vec()
    }

    fn code_with_groups(pattern: &str, width: UnitWidth) -> (Vec<u8>, usize) {
        let regex = Regex::new(pattern, "").expect("pattern compiles");
        let code = jit_codegen::compile(&regex.program, width).expect("pattern is supported");
        (code.bytes().to_vec(), code.group_count())
    }

    fn utf16(pattern: &str, input: &[u16], start: usize, work: u64) -> Execution {
        let (bytes, group_count) = code_with_groups(pattern, UnitWidth::Utf16);
        execute_with_options(
            &bytes,
            Options {
                width: UnitWidth::Utf16,
                group_count,
                stack_capacity: DEFAULT_STACK_CAPACITY,
            },
            Subject::Utf16(input),
            start,
            work,
        )
        .unwrap()
    }

    fn utf16_flags(
        pattern: &str,
        flags: &str,
        input: &[u16],
        start: usize,
        work: u64,
    ) -> Execution {
        let regex = Regex::new(pattern, flags).expect("pattern compiles");
        let code =
            jit_codegen::compile(&regex.program, UnitWidth::Utf16).expect("pattern is supported");
        execute_with_options(
            code.bytes(),
            Options {
                width: UnitWidth::Utf16,
                group_count: code.group_count(),
                stack_capacity: DEFAULT_STACK_CAPACITY,
            },
            Subject::Utf16(input),
            start,
            work,
        )
        .unwrap()
    }

    fn latin1(pattern: &str, input: &[u8], start: usize, work: u64) -> Execution {
        let (bytes, group_count) = code_with_groups(pattern, UnitWidth::Latin1);
        execute_with_options(
            &bytes,
            Options {
                width: UnitWidth::Latin1,
                group_count,
                stack_capacity: DEFAULT_STACK_CAPACITY,
            },
            Subject::Latin1(input),
            start,
            work,
        )
        .unwrap()
    }

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn literals_and_anchors_execute() {
        let input = units("xxabc");
        assert_eq!(utf16("abc", &input, 2, 100).outcome, Outcome::Match(5));
        assert_eq!(utf16("abc", &input, 0, 100).outcome, Outcome::NoMatch);
        assert_eq!(utf16("^abc", &input, 2, 100).outcome, Outcome::NoMatch);
        assert_eq!(
            utf16("^abc", &units("abc"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(utf16("abc$", &input, 2, 100).outcome, Outcome::Match(5));
        assert_eq!(
            utf16("abc$", &units("abcx"), 0, 100).outcome,
            Outcome::NoMatch
        );
    }

    #[test]
    fn classes_and_repeats_execute() {
        assert_eq!(
            utf16("[a-c]{2}", &units("ab"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("[a-c]{2}", &units("ad"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("a{0,3}", &units("aaab"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("a{0,3}", &units("b"), 0, 100).outcome,
            Outcome::Match(0)
        );
        assert_eq!(
            utf16("a{0,3}$", &units("aaa"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("a{0,3}$", &units("aaaab"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(utf16(".b", &units("\nb"), 0, 100).outcome, Outcome::NoMatch);
    }

    #[test]
    fn latin1_and_utf16_subjects_execute() {
        assert_eq!(latin1("abc", b"xxabc", 2, 100).outcome, Outcome::Match(5));
        assert_eq!(latin1("[a-c]{2}", b"ab", 0, 100).outcome, Outcome::Match(2));
        assert_eq!(latin1("a{0,3}", b"aaab", 0, 100).outcome, Outcome::Match(3));
    }

    #[test]
    fn empty_input_and_entry_bounds_are_explicit() {
        assert_eq!(utf16("", &[], 0, 100).outcome, Outcome::Match(0));
        assert_eq!(utf16("^$", &[], 0, 100).outcome, Outcome::Match(0));
        assert_eq!(utf16("a", &[], 0, 100).outcome, Outcome::NoMatch);
        assert_eq!(utf16("abc", &units("ab"), 0, 100).outcome, Outcome::NoMatch);
        assert_eq!(
            utf16("abc", &units("abc"), 4, 100).outcome,
            Outcome::NoMatch
        );
    }

    #[test]
    fn lone_surrogates_are_units() {
        let input = [0xD800u16, 0x0061];
        let bytes = code("a", UnitWidth::Utf16);
        let result = execute(&bytes, UnitWidth::Utf16, Subject::Utf16(&input), 1, 100).unwrap();
        assert_eq!(result.outcome, Outcome::Match(2));

        let regex = Regex::new_utf16(&[0xD800], Flags::default()).expect("lone surrogate");
        let code = jit_codegen::compile(&regex.program, UnitWidth::Utf16).expect("supported");
        let result = execute(
            code.bytes(),
            UnitWidth::Utf16,
            Subject::Utf16(&input),
            0,
            100,
        )
        .unwrap();
        assert_eq!(result.outcome, Outcome::Match(1));
    }

    #[test]
    fn backtracking_patterns_execute() {
        assert_eq!(utf16("a|b", &units("b"), 0, 100).outcome, Outcome::Match(1));
        assert_eq!(utf16("a|", &[], 0, 100).outcome, Outcome::Match(0));
        assert_eq!(utf16("|a", &units("a"), 0, 100).outcome, Outcome::Match(0));
        assert_eq!(
            utf16("(?:ab|a)c", &units("ac"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("a{0,3}b", &units("aaab"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("a{0,3}b", &units("aaacb"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("a{0,3}ab", &units("aaab"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("a{0,3}?b", &units("aaab"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("(?:a{0,2}){2}", &units("aaaa"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("(?:|a)b", &units("b"), 0, 100).outcome,
            Outcome::Match(1)
        );
    }

    #[test]
    fn intersecting_class_surrogates_execute() {
        let pattern = r"[\uD800-\uD802]x|[\uD801-\uD803]y";
        let input = [0xD800u16, 0x0078];
        assert_eq!(utf16(pattern, &input, 0, 100).outcome, Outcome::Match(2));
        let input = [0xD803u16, 0x0079];
        assert_eq!(utf16(pattern, &input, 0, 100).outcome, Outcome::Match(2));
        let input = [0xD801u16, 0x0079];
        assert_eq!(utf16(pattern, &input, 0, 100).outcome, Outcome::Match(2));
        let input = [0xD800u16, 0x0079];
        assert_eq!(utf16(pattern, &input, 0, 100).outcome, Outcome::NoMatch);
    }

    #[test]
    fn zero_width_repetitions_terminate() {
        for (pattern, input, expected) in [
            ("(?:){2,3}a", "a", Outcome::Match(1)),
            ("(?:a?){2,3}b", "b", Outcome::Match(1)),
            ("(?:a?){2,3}b", "aab", Outcome::Match(3)),
            ("(?:a*){2,3}b", "b", Outcome::Match(1)),
            ("(?:a*){2,3}b", "aaab", Outcome::Match(4)),
            ("(?:){2,3}a", "", Outcome::NoMatch),
        ] {
            assert_eq!(
                utf16(pattern, &units(input), 0, 100).outcome,
                expected,
                "{pattern} {input}"
            );
        }
        assert_eq!(
            utf16("(?:a?){16}", &units("a"), 0, 4).outcome,
            Outcome::Exhausted
        );
    }

    #[test]
    fn intersecting_class_dispatch_executes() {
        for (input, expected) in [
            ("ax", Outcome::Match(2)),
            ("bx", Outcome::Match(2)),
            ("cx", Outcome::Match(2)),
            ("dx", Outcome::NoMatch),
            ("ay", Outcome::NoMatch),
            ("by", Outcome::Match(2)),
            ("cy", Outcome::Match(2)),
            ("dy", Outcome::Match(2)),
            ("cz", Outcome::NoMatch),
        ] {
            assert_eq!(
                utf16("[a-c]x|[b-d]y", &units(input), 0, 100).outcome,
                expected,
                "{input}"
            );
        }

        let result = utf16("([a-c]x)|([b-d]y)", &units("by"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((0, 2)), None, Some((0, 2))]);
    }

    #[test]
    fn ordered_literal_prefixes_execute() {
        assert_eq!(
            utf16("a|ab", &units("ab"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("ab|a", &units("ac"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("(?:a|ab)c", &units("abc"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("(?:ab|a)c", &units("ac"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("(?:ab|a)bc", &units("abc"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("(?:a|ab|abc)d", &units("abcd"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("(?:abc|ab|a)d", &units("ad"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("(?:a|aa|aaa)b", &units("aaab"), 0, 100).outcome,
            Outcome::Match(4)
        );

        let result = utf16("(a|ab)c", &units("abc"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(3));
        assert_eq!(result.captures, vec![Some((0, 3)), Some((0, 2))]);

        let result = utf16("(ab|a)c", &units("ac"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((0, 2)), Some((0, 1))]);
    }

    #[test]
    fn ordered_prefix_surrogates_execute() {
        let pattern = [0xD800u16, 0x0061, 0x007C, 0xD800, 0x0062];
        let regex = Regex::new_utf16(&pattern, Flags::default()).unwrap();
        let code = jit_codegen::compile(&regex.program, UnitWidth::Utf16).expect("supported");
        for (input, expected) in [
            ([0xD800u16, 0x0062], Outcome::Match(2)),
            ([0xD800, 0x0061], Outcome::Match(2)),
            ([0xD800, 0x0063], Outcome::NoMatch),
        ] {
            let execution = execute_with_options(
                code.bytes(),
                Options {
                    width: UnitWidth::Utf16,
                    group_count: code.group_count(),
                    stack_capacity: DEFAULT_STACK_CAPACITY,
                },
                Subject::Utf16(&input),
                0,
                100,
            )
            .unwrap();
            assert_eq!(execution.outcome, expected);
        }
    }

    #[test]
    fn literal_trie_executes() {
        for input in ["cat", "car", "can"] {
            assert_eq!(
                utf16("cat|car|can", &units(input), 0, 100).outcome,
                Outcome::Match(3),
                "{input}"
            );
        }
        for input in ["cab", "ca", "dog", ""] {
            assert_eq!(
                utf16("cat|car|can", &units(input), 0, 100).outcome,
                Outcome::NoMatch,
                "{input}"
            );
        }
        assert_eq!(
            utf16("cat|car|can", &units("catx"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("(?:cat|car|can)", &units("car"), 0, 100).outcome,
            Outcome::Match(3)
        );
        // Prefix literals keep alternative order and use the choice path.
        assert_eq!(
            utf16("a|ab", &units("ab"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("ab|a", &units("ab"), 0, 100).outcome,
            Outcome::Match(2)
        );
    }

    #[test]
    fn deterministic_alternation_executes() {
        assert_eq!(utf16("a|b", &units("b"), 0, 100).outcome, Outcome::Match(1));
        assert_eq!(
            utf16("a|bc", &units("bc"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("[a-c]|xy", &units("b"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("[a-c]|xy", &units("xy"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("[a-c]|xy", &units("y"), 0, 100).outcome,
            Outcome::NoMatch
        );
        let result = utf16("(a)|(b)", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None, Some((0, 1))]);
        assert_eq!(
            utf16("ab|ac", &units("ac"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(utf16("a|", &[], 0, 100).outcome, Outcome::Match(0));
        assert_eq!(utf16("a|a", &units("a"), 0, 100).outcome, Outcome::Match(1));
        assert_eq!(
            utf16("(?=a)a|b", &units("a"), 0, 100).outcome,
            Outcome::Match(1)
        );
    }

    #[test]
    fn optional_empty_body_captures() {
        let result = utf16("(a{0,2})?b", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None]);

        let result = utf16("(a*)?b", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None]);

        let result = utf16("(a?)?b", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None]);

        let result = utf16("(a|)?b", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None]);

        let result = utf16("(a{0,2})?b", &units("aab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(3));
        assert_eq!(result.captures, vec![Some((0, 3)), Some((0, 2))]);

        let result = utf16("(a*)?b", &units("aaab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(4));
        assert_eq!(result.captures, vec![Some((0, 4)), Some((0, 3))]);

        // The inner empty capture is observable, so an optional body that
        // cannot consume must be skipped.
        let result = utf16("(a{0,2}){0,2}b", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None]);
    }

    #[test]
    fn fixed_width_assertions_execute() {
        assert_eq!(
            utf16("(?=a)a", &units("a"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("(?=a)a", &units("b"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("(?!a)b", &units("b"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("(?!a)b", &units("ab"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("(?<=a)b", &units("ab"), 1, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("(?<=a)b", &units("bb"), 1, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("(?<!a)b", &units("bb"), 1, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("(?<!a)b", &units("ab"), 1, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("(?=ab)abc", &units("abc"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("(?<=ab)c", &units("abc"), 2, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("(?=(?:ab){2})abab", &units("abab"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("(?<=^a)b", &units("ab"), 1, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("(?=\\babc)abc", &units("abc"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("(?=)a", &units("a"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("(?! )a", &units("a"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("(?!)a", &units("a"), 0, 100).outcome,
            Outcome::NoMatch
        );
    }

    #[test]
    fn assertion_alternatives_execute() {
        for (pattern, input, start, expected) in [
            ("(?=a|b)[ab]", "a", 0, Outcome::Match(1)),
            ("(?=a|b)[ab]", "b", 0, Outcome::Match(1)),
            ("(?=a|b)[ab]", "c", 0, Outcome::NoMatch),
            ("(?!a|b)c", "cc", 0, Outcome::Match(1)),
            ("(?!a|b)c", "ac", 0, Outcome::NoMatch),
            ("(?<=a|b)c", "ac", 1, Outcome::Match(2)),
            ("(?<=a|b)c", "bc", 1, Outcome::Match(2)),
            ("(?<=a|b)c", "cc", 1, Outcome::NoMatch),
            ("(?<!a|b)c", "cc", 1, Outcome::Match(2)),
            ("(?<!a|b)c", "ac", 1, Outcome::NoMatch),
            ("(?=ab|cd)ab", "ab", 0, Outcome::Match(2)),
            ("(?=ab|cd)cd", "cd", 0, Outcome::Match(2)),
            ("(?<=ab|cd)e", "abe", 2, Outcome::Match(3)),
            ("(?<=ab|cd)e", "cde", 2, Outcome::Match(3)),
            ("(?=ab|ac)ac", "ac", 0, Outcome::Match(2)),
            ("(?=ab|ac)ab", "ab", 0, Outcome::Match(2)),
            ("(?=ab|ac)ad", "ad", 0, Outcome::NoMatch),
            ("(?<=ab|ac)e", "ace", 2, Outcome::Match(3)),
            ("(?<=ab|ac)e", "abe", 2, Outcome::Match(3)),
            ("(?<=ab|ac)e", "ade", 2, Outcome::NoMatch),
            ("(?!ab|ac)ad", "ad", 0, Outcome::Match(2)),
            ("(?!ab|ac)ac", "ac", 0, Outcome::NoMatch),
            ("(?=^|$)a", "a", 0, Outcome::Match(1)),
            ("(?=^|$)a", "ba", 1, Outcome::NoMatch),
            ("(?=a|ab)a", "a", 0, Outcome::Match(1)),
            ("(?=a|ab)a", "ab", 0, Outcome::Match(1)),
            ("(?=ab|a)a", "ab", 0, Outcome::Match(1)),
            ("(?=a|bc)a", "a", 0, Outcome::Match(1)),
            ("(?=a|bc)a", "bc", 0, Outcome::NoMatch),
            ("(?!a|ab)b", "b", 0, Outcome::Match(1)),
            ("(?!a|ab)b", "ab", 0, Outcome::NoMatch),
            ("(?!a|ab)b", "ac", 0, Outcome::NoMatch),
            ("(?!ab|a)c", "c", 0, Outcome::Match(1)),
            ("(?!ab|a)c", "ac", 0, Outcome::NoMatch),
            ("(?=a|)b", "b", 0, Outcome::Match(1)),
            ("(?=a|)b", "ab", 0, Outcome::NoMatch),
            ("(?=a|)b", "ab", 1, Outcome::Match(2)),
        ] {
            let result = utf16(pattern, &units(input), start, 100);
            assert_eq!(result.outcome, expected, "{pattern} {input} {start}");
        }

        let result = utf16("(?=(a)|(b))[ab]", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None, Some((0, 1))]);

        let result = utf16("(?!(a)|(b))c", &units("cc"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None, None]);

        let result = utf16("(?=(a)|(b))[ab]", &units("c"), 0, 100);
        assert_eq!(result.outcome, Outcome::NoMatch);
        assert!(result.captures.iter().all(Option::is_none));

        let result = utf16("(?=(ab)|(ac))ac", &units("ac"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((0, 2)), None, Some((0, 2))]);

        let result = utf16("(?<=(ab)|(ac))e", &units("ace"), 2, 100);
        assert_eq!(result.outcome, Outcome::Match(3));
        assert_eq!(result.captures, vec![Some((2, 3)), None, Some((0, 2))]);

        let result = utf16("(?=(ab)|(ac))ad", &units("ad"), 0, 100);
        assert_eq!(result.outcome, Outcome::NoMatch);
        assert!(result.captures.iter().all(Option::is_none));

        let result = utf16("(?=(a)|(ab))a", &units("ab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), Some((0, 1)), None]);

        let result = utf16("(?=(ab)|(a))a", &units("ab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), Some((0, 2)), None]);

        let result = utf16("(?=(ab)|(a))a", &units("ac"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None, Some((0, 1))]);
    }

    #[test]
    fn variable_width_assertion_surrogates_execute() {
        let pattern = [
            0x0028, 0x003F, 0x003D, 0xD800, 0x0061, 0x007C, 0xD800, 0x0062, 0x0029, 0xD800, 0x0062,
        ];
        let regex = Regex::new_utf16(&pattern, Flags::default()).unwrap();
        let code = jit_codegen::compile(&regex.program, UnitWidth::Utf16).expect("supported");
        for (input, expected) in [
            ([0xD800u16, 0x0062], Outcome::Match(2)),
            ([0xD800, 0x0061], Outcome::NoMatch),
            ([0xD800, 0x0063], Outcome::NoMatch),
        ] {
            let execution = execute_with_options(
                code.bytes(),
                Options {
                    width: UnitWidth::Utf16,
                    group_count: code.group_count(),
                    stack_capacity: DEFAULT_STACK_CAPACITY,
                },
                Subject::Utf16(&input),
                0,
                100,
            )
            .unwrap();
            assert_eq!(execution.outcome, expected);
        }
    }

    #[test]
    fn assertion_captures_roll_back() {
        let result = utf16("(?=(a))a", &units("a"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), Some((0, 1))]);

        let result = utf16("(?!(a))b", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None]);

        let result = utf16("(?<=(a))b", &units("ab"), 1, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((1, 2)), Some((0, 1))]);

        let result = utf16("(?<!(a))b", &units("cb"), 1, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((1, 2)), None]);

        let result = utf16("(?=(a))a", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::NoMatch);
        assert!(result.captures.iter().all(Option::is_none));
    }

    #[test]
    fn assertion_work_is_bounded() {
        let input = units("a");
        assert_eq!(utf16("(?=a)a", &input, 0, 4).outcome, Outcome::Match(1));
        assert_eq!(utf16("(?=a)a", &input, 0, 3).outcome, Outcome::Exhausted);
        let input = units("b");
        assert_eq!(utf16("(?!a)b", &input, 0, 4).outcome, Outcome::Match(1));
        assert_eq!(utf16("(?!a)b", &input, 0, 3).outcome, Outcome::Exhausted);
        let input = units("ab");
        assert_eq!(utf16("(?<=a)b", &input, 1, 4).outcome, Outcome::Match(2));
        assert_eq!(utf16("(?<=a)b", &input, 1, 3).outcome, Outcome::Exhausted);
    }

    #[test]
    fn backreferences_execute() {
        let result = utf16("(a)\\1", &units("aa"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((0, 2)), Some((0, 1))]);

        assert_eq!(
            utf16("(a)\\1", &units("ab"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("(a)\\1", &units("a"), 0, 100).outcome,
            Outcome::NoMatch
        );

        let result = utf16("(a)(b)\\2\\1", &units("abba"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(4));
        assert_eq!(
            result.captures,
            vec![Some((0, 4)), Some((0, 1)), Some((1, 2))]
        );

        assert_eq!(utf16("(a)?\\1", &[], 0, 100).outcome, Outcome::Match(0));
        assert_eq!(
            utf16("(a)?\\1", &units("a"), 0, 100).outcome,
            Outcome::Match(0)
        );

        let result = utf16("(a*)\\1", &units("aaaa"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(4));
        assert_eq!(result.captures, vec![Some((0, 4)), Some((0, 2))]);

        let result = utf16("(?<x>a)\\k<x>", &units("aa"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((0, 2)), Some((0, 1))]);

        assert_eq!(
            utf16("(?:(?<x>a)|(?<x>b))\\k<x>", &units("aa"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("(?:(?<x>a)|(?<x>b))\\k<x>", &units("bb"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16("(?:(?<x>a)|(?<x>b))\\k<x>", &units("ab"), 0, 100).outcome,
            Outcome::NoMatch
        );
    }

    #[test]
    fn backreference_work_is_bounded() {
        let input = units("aa");
        assert_eq!(utf16("(a)\\1", &input, 0, 4).outcome, Outcome::Match(2));
        assert_eq!(utf16("(a)\\1", &input, 0, 3).outcome, Outcome::Exhausted);
    }

    #[test]
    fn ascii_case_insensitive_matches() {
        assert_eq!(
            utf16_flags("abc", "i", &units("AbC"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16_flags("abc", "i", &units("ABD"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16_flags("[a-c]+", "i", &units("AbC"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16_flags("[^a]", "i", &units("A"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16_flags("[^a]", "i", &units("b"), 0, 100).outcome,
            Outcome::Match(1)
        );
        let result = utf16_flags("(a)b", "i", &units("Ab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((0, 2)), Some((0, 1))]);
    }

    #[test]
    fn word_boundaries_execute() {
        assert_eq!(
            utf16("\\babc\\b", &units("abc"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16("\\babc\\b", &units(" abc "), 1, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("\\babc\\b", &units("xabc"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("\\babc\\b", &units("xabc"), 1, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("\\Babc", &units("xabc"), 1, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("\\Babc", &units("abc"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(utf16("\\b", &[], 0, 100).outcome, Outcome::NoMatch);
        assert_eq!(utf16("\\B", &[], 0, 100).outcome, Outcome::Match(0));
        assert_eq!(utf16("\\b", &units("a"), 0, 100).outcome, Outcome::Match(0));
        assert_eq!(utf16("\\b", &units("a"), 1, 100).outcome, Outcome::Match(1));
        assert_eq!(utf16("\\B", &units("a"), 0, 100).outcome, Outcome::NoMatch);
        assert_eq!(utf16("\\B", &units("a"), 1, 100).outcome, Outcome::NoMatch);
        assert_eq!(utf16("\\b", &[0xD800], 0, 100).outcome, Outcome::NoMatch);
        assert_eq!(utf16("\\B", &[0xD800], 0, 100).outcome, Outcome::Match(0));
    }

    #[test]
    fn multiline_anchors_execute() {
        assert_eq!(
            utf16_flags("^abc", "m", &units("x\nabc"), 2, 100).outcome,
            Outcome::Match(5)
        );
        assert_eq!(
            utf16_flags("abc$", "m", &units("abc\nx"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16_flags("^$", "m", &units("a\n\nb"), 2, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(
            utf16_flags("^abc$", "m", &units("x\nabc\ny"), 2, 100).outcome,
            Outcome::Match(5)
        );
        assert_eq!(
            utf16_flags("^", "m", &units("\r\n"), 1, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16_flags("$", "m", &units("\r\n"), 0, 100).outcome,
            Outcome::Match(0)
        );
        assert_eq!(
            utf16_flags("$", "m", &units("\r\n"), 1, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16_flags("^", "m", &units("\r\n"), 2, 100).outcome,
            Outcome::Match(2)
        );
    }

    #[test]
    fn word_and_multiline_work_is_bounded() {
        let input = units("abc");
        assert_eq!(utf16("\\babc\\b", &input, 0, 5).outcome, Outcome::Match(3));
        assert_eq!(utf16("\\babc\\b", &input, 0, 4).outcome, Outcome::Exhausted);
        assert_eq!(
            utf16_flags("^abc", "m", &input, 0, 4).outcome,
            Outcome::Match(3)
        );
        assert_eq!(
            utf16_flags("^abc", "m", &input, 0, 3).outcome,
            Outcome::Exhausted
        );
    }

    #[test]
    fn unbounded_simple_repeats_execute() {
        assert_eq!(utf16("a*", &[], 0, 100).outcome, Outcome::Match(0));
        assert_eq!(
            utf16("a*", &units("aaa"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(utf16("a*", &units("b"), 0, 100).outcome, Outcome::Match(0));
        assert_eq!(utf16("a+", &[], 0, 100).outcome, Outcome::NoMatch);
        assert_eq!(
            utf16("a+", &units("aaa"), 0, 100).outcome,
            Outcome::Match(3)
        );
        assert_eq!(utf16("a+", &units("b"), 0, 100).outcome, Outcome::NoMatch);
        assert_eq!(
            utf16("a*?", &units("aaa"), 0, 100).outcome,
            Outcome::Match(0)
        );
        assert_eq!(
            utf16("a+?", &units("aaa"), 0, 100).outcome,
            Outcome::Match(1)
        );
        assert_eq!(
            utf16("[a-c]*", &units("ab"), 0, 100).outcome,
            Outcome::Match(2)
        );
        assert_eq!(utf16(".*", &units("ab"), 0, 100).outcome, Outcome::Match(2));
        assert_eq!(utf16(".*", &units("\n"), 0, 100).outcome, Outcome::Match(0));
        assert_eq!(
            utf16("a*b", &units("aaab"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("a*b", &units("aaac"), 0, 100).outcome,
            Outcome::NoMatch
        );
        assert_eq!(
            utf16("a*?b", &units("aaab"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(
            utf16("a+b", &units("aaab"), 0, 100).outcome,
            Outcome::Match(4)
        );
        assert_eq!(utf16("a+b", &units("b"), 0, 100).outcome, Outcome::NoMatch);
    }

    #[test]
    fn unbounded_repeats_capture_and_backtrack() {
        let result = utf16("(a*)b", &units("aaab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(4));
        assert_eq!(result.captures, vec![Some((0, 4)), Some((0, 3))]);

        let result = utf16("(a*)b", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), Some((0, 0))]);

        let result = utf16("(a+)b", &units("aaab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(4));
        assert_eq!(result.captures, vec![Some((0, 4)), Some((0, 3))]);

        let result = utf16("(a*)", &units("aaa"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(3));
        assert_eq!(result.captures, vec![Some((0, 3)), Some((0, 3))]);
    }

    #[test]
    fn unbounded_repeat_work_and_stack() {
        let input = units("aaa");
        assert_eq!(utf16("a*", &input, 0, 5).outcome, Outcome::Match(3));
        assert_eq!(utf16("a*", &input, 0, 4).outcome, Outcome::Exhausted);
        assert_eq!(utf16("a*?", &input, 0, 1).outcome, Outcome::Match(0));
        assert_eq!(utf16("a*?", &input, 0, 0).outcome, Outcome::Exhausted);

        let (bytes, group_count) = code_with_groups("a*", UnitWidth::Utf16);
        let result = execute_with_options(
            &bytes,
            Options {
                width: UnitWidth::Utf16,
                group_count,
                stack_capacity: 0,
            },
            Subject::Utf16(&input),
            0,
            100,
        )
        .unwrap();
        assert_eq!(result.outcome, Outcome::StackExhausted);
    }

    #[test]
    fn captures_and_rollback_execute() {
        let result = utf16("(a)", &units("a"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), Some((0, 1))]);

        let result = utf16("(a)(b)", &units("ab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(
            result.captures,
            vec![Some((0, 2)), Some((0, 1)), Some((1, 2))]
        );

        let result = utf16("(a|b)c", &units("bc"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(result.captures, vec![Some((0, 2)), Some((0, 1))]);

        let result = utf16("(a)?b", &units("b"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.captures, vec![Some((0, 1)), None]);

        let result = utf16("(a){2,3}", &units("aaa"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(3));
        assert_eq!(result.captures, vec![Some((0, 3)), Some((2, 3))]);

        let result = utf16("(a|(b))c", &units("bc"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(2));
        assert_eq!(
            result.captures,
            vec![Some((0, 2)), Some((0, 1)), Some((0, 1))]
        );

        let result = utf16("(a{0,2})b", &units("aab"), 0, 100);
        assert_eq!(result.outcome, Outcome::Match(3));
        assert_eq!(result.captures, vec![Some((0, 3)), Some((0, 2))]);
    }

    #[test]
    fn work_budget_covers_backward_transfers() {
        // `ab|a` is prefix-overlapping, so the literal trie declines it and
        // the first alternative must backtrack to the second.
        let input = units("ac");
        for budget in 1..=3 {
            assert_eq!(
                utf16("ab|a", &input, 0, budget).outcome,
                Outcome::Exhausted,
                "budget {budget}"
            );
        }
        assert_eq!(utf16("ab|a", &input, 0, 4).outcome, Outcome::Match(1));
    }

    #[test]
    fn bounded_stack_is_enforced() {
        let bytes = code("ab|a", UnitWidth::Utf16);
        let result = execute_with_options(
            &bytes,
            Options {
                width: UnitWidth::Utf16,
                group_count: 0,
                stack_capacity: 0,
            },
            Subject::Utf16(&units("ac")),
            0,
            100,
        )
        .unwrap();
        assert_eq!(result.outcome, Outcome::StackExhausted);
        assert_eq!(result.stack_used, 0);

        let result = execute_with_options(
            &bytes,
            Options {
                width: UnitWidth::Utf16,
                group_count: 0,
                stack_capacity: 24,
            },
            Subject::Utf16(&units("ac")),
            0,
            100,
        )
        .unwrap();
        assert_eq!(result.outcome, Outcome::Match(1));
        assert_eq!(result.stack_used, 24);
    }

    #[test]
    fn work_budget_is_explicit() {
        let input = units("aaaa");
        assert_eq!(utf16("aaaa", &input, 0, 4).outcome, Outcome::Match(4));
        assert_eq!(utf16("aaaa", &input, 0, 3).outcome, Outcome::Exhausted);
        assert_eq!(utf16("a{0,3}", &input, 0, 1).outcome, Outcome::Exhausted);
    }

    #[test]
    fn decoder_rejects_unknown_instructions() {
        let bytes = [0u8; 4];
        assert_eq!(
            execute(&bytes, UnitWidth::Utf16, Subject::Utf16(&units("a")), 0, 10),
            Err(DecodeError::UnknownInstruction)
        );
    }

    #[test]
    fn decoder_rejects_truncated_and_mismatched_input() {
        let bytes = code("a", UnitWidth::Utf16);
        assert_eq!(
            execute(
                &bytes[..2],
                UnitWidth::Utf16,
                Subject::Utf16(&units("a")),
                0,
                10
            ),
            Err(DecodeError::Truncated)
        );
        assert_eq!(
            execute(&bytes, UnitWidth::Utf16, Subject::Latin1(b"a"), 0, 10),
            Err(DecodeError::WidthMismatch)
        );
    }
}
