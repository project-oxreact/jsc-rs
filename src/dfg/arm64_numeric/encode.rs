// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/assembler/{ARM64Assembler.h,MacroAssemblerARM64.h}
//   Source/JavaScriptCore/dfg/DFGOSRExit.cpp
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Checked ARM64 word encoding, bounded branch relocation and an independent
//! decoder for the numeric sequences.
//!
//! The encodings follow the pinned `ARM64Assembler.h` forms and are compared
//! with Apple `as` fixtures in the tests. No executable memory is allocated.

use super::{BailoutKind, Condition, Fpr, Gpr, Instruction};
use std::collections::BTreeMap;

pub const MAX_PROGRAM_WORDS: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchKind {
    B,
    Bcond(Condition),
    Bailout(BailoutKind),
    Call(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relocation {
    pub word_index: usize,
    pub label: u32,
    pub kind: BranchKind,
    /// Instruction-relative displacement written into the word.
    pub offset: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedProgram {
    pub words: Vec<u32>,
    pub relocations: Vec<Relocation>,
    pub labels: BTreeMap<u32, usize>,
    /// First bailout stub word, retained for callers that only need one.
    pub bailout_offset: Option<usize>,
    /// One trampoline word per distinct bailout kind.
    pub bailout_offsets: BTreeMap<BailoutKind, usize>,
    /// One trampoline word per distinct call builtin.
    pub call_stubs: BTreeMap<u32, usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    TooManyWords,
    DuplicateLabel(u32),
    UnknownLabel(u32),
    BranchOutOfRange { from: usize, to: usize },
    FrameOutOfRange { slot: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    UnknownWord(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodedWord {
    Instruction(Instruction),
    MovZ {
        dst: Gpr,
        imm16: u16,
        shift: u32,
        is64: bool,
    },
    MovK {
        dst: Gpr,
        imm16: u16,
        shift: u32,
        is64: bool,
    },
    B {
        offset: i32,
    },
    Bl {
        offset: i32,
    },
    Bcond {
        condition: Condition,
        offset: i32,
    },
    Ret,
    Frame {
        load: bool,
        fpr: bool,
        wide: bool,
        register: u8,
        slot: u32,
    },
}

impl DecodedWord {
    pub fn word(self) -> u32 {
        match self {
            Self::Instruction(instruction) => {
                encode_instruction(&instruction)
                    .expect("decoded instruction re-encodes")
                    .words[0]
            }
            Self::MovZ {
                dst,
                imm16,
                shift,
                is64,
            } => mov_word(true, is64, dst, imm16, shift),
            Self::MovK {
                dst,
                imm16,
                shift,
                is64,
            } => mov_word(false, is64, dst, imm16, shift),
            Self::B { offset } => encode_branch(BranchKind::B, offset).unwrap(),
            Self::Bl { offset } => encode_branch(BranchKind::Call(0), offset).unwrap(),
            Self::Bcond { condition, offset } => {
                encode_branch(BranchKind::Bcond(condition), offset).unwrap()
            }
            Self::Ret => 0xd65f_03c0,
            Self::Frame {
                load,
                fpr,
                wide,
                register,
                slot,
            } => frame_word(load, fpr, wide, register, slot).unwrap(),
        }
    }
}

fn rd(register: Fpr) -> u32 {
    u32::from(register.0) & 31
}

fn gd(register: Gpr) -> u32 {
    u32::from(register.0) & 31
}

fn cond_code(condition: Condition) -> u32 {
    match condition {
        Condition::Eq => 0,
        Condition::Ne => 1,
        Condition::Hs => 2,
        Condition::Lo => 3,
        Condition::Mi => 4,
        Condition::Pl => 5,
        Condition::Vs => 6,
        Condition::Vc => 7,
        Condition::Hi => 8,
        Condition::Ls => 9,
        Condition::Ge => 10,
        Condition::Lt => 11,
        Condition::Gt => 12,
        Condition::Le => 13,
    }
}

fn condition_from_code(code: u32) -> Option<Condition> {
    Some(match code & 0xf {
        0 => Condition::Eq,
        1 => Condition::Ne,
        2 => Condition::Hs,
        3 => Condition::Lo,
        4 => Condition::Mi,
        5 => Condition::Pl,
        6 => Condition::Vs,
        7 => Condition::Vc,
        8 => Condition::Hi,
        9 => Condition::Ls,
        10 => Condition::Ge,
        11 => Condition::Lt,
        12 => Condition::Gt,
        13 => Condition::Le,
        _ => return None,
    })
}

fn inverted(condition: Condition) -> Condition {
    match condition {
        Condition::Eq => Condition::Ne,
        Condition::Ne => Condition::Eq,
        Condition::Hs => Condition::Lo,
        Condition::Lo => Condition::Hs,
        Condition::Mi => Condition::Pl,
        Condition::Pl => Condition::Mi,
        Condition::Vs => Condition::Vc,
        Condition::Vc => Condition::Vs,
        Condition::Hi => Condition::Ls,
        Condition::Ls => Condition::Hi,
        Condition::Ge => Condition::Lt,
        Condition::Lt => Condition::Ge,
        Condition::Gt => Condition::Le,
        Condition::Le => Condition::Gt,
    }
}

fn frame_word(
    load: bool,
    fpr: bool,
    wide: bool,
    register: u8,
    slot: u32,
) -> Result<u32, EncodeError> {
    let immediate = if wide || fpr {
        slot
    } else {
        slot.saturating_mul(2)
    };
    if immediate > 0xfff {
        return Err(EncodeError::FrameOutOfRange { slot });
    }
    let base = match (load, fpr, wide) {
        (true, false, false) => 0xb940_0000,
        (false, false, false) => 0xb900_0000,
        (true, false, true) => 0xf940_0000,
        (false, false, true) => 0xf900_0000,
        (true, true, _) => 0xfd40_0000,
        (false, true, _) => 0xfd00_0000,
    };
    Ok(base | (immediate << 10) | (28 << 5) | u32::from(register))
}

fn mov_word(is_movz: bool, is64: bool, dst: Gpr, imm16: u16, shift: u32) -> u32 {
    let base = match (is_movz, is64) {
        (true, false) => 0x5280_0000,
        (true, true) => 0xd280_0000,
        (false, false) => 0x7280_0000,
        (false, true) => 0xf280_0000,
    };
    base | (u32::from(imm16) << 5) | ((shift / 16) << 21) | gd(dst)
}

fn mov_chunks(value: u64, is64: bool) -> Vec<(u16, u32)> {
    let chunks = if is64 { 4 } else { 2 };
    let mut nonzero = Vec::new();
    for index in 0..chunks {
        let part = ((value >> (index * 16)) & 0xffff) as u16;
        if part != 0 {
            nonzero.push((part, index * 16));
        }
    }
    if nonzero.is_empty() {
        vec![(0, 0)]
    } else {
        nonzero
    }
}

fn mov_sequence(value: u64, is64: bool, dst: Gpr) -> Vec<u32> {
    let chunks = mov_chunks(value, is64);
    chunks
        .iter()
        .enumerate()
        .map(|(index, (part, shift))| mov_word(index == 0, is64, dst, *part, *shift))
        .collect()
}

fn encode_branch(kind: BranchKind, offset: i32) -> Result<u32, EncodeError> {
    match kind {
        BranchKind::B => {
            if !(-(1 << 25)..(1 << 25)).contains(&offset) {
                return Err(EncodeError::BranchOutOfRange {
                    from: 0,
                    to: offset.max(0) as usize,
                });
            }
            Ok(0x1400_0000 | ((offset as u32) & 0x03ff_ffff))
        }
        BranchKind::Bcond(condition) => {
            if !(-(1 << 18)..(1 << 18)).contains(&offset) {
                return Err(EncodeError::BranchOutOfRange {
                    from: 0,
                    to: offset.max(0) as usize,
                });
            }
            Ok(0x5400_0000 | (((offset as u32) & 0x7ffff) << 5) | cond_code(condition))
        }
        BranchKind::Bailout(_) => {
            if !(-(1 << 18)..(1 << 18)).contains(&offset) {
                return Err(EncodeError::BranchOutOfRange {
                    from: 0,
                    to: offset.max(0) as usize,
                });
            }
            Ok(0x5400_0000 | (((offset as u32) & 0x7ffff) << 5) | cond_code(Condition::Vs))
        }
        BranchKind::Call(_) => {
            if !(-(1 << 25)..(1 << 25)).contains(&offset) {
                return Err(EncodeError::BranchOutOfRange {
                    from: 0,
                    to: offset.max(0) as usize,
                });
            }
            Ok(0x9400_0000 | ((offset as u32) & 0x03ff_ffff))
        }
    }
}

fn instruction_words(instruction: &Instruction) -> usize {
    match instruction {
        Instruction::MovImm32 { value, .. } => mov_chunks(u64::from(*value), false).len(),
        Instruction::MovImm64 { value, .. } => mov_chunks(*value, true).len(),
        Instruction::FmovBits { bits, .. } => mov_chunks(*bits, true).len() + 1,
        Instruction::Label(_) => 0,
        _ => 1,
    }
}

fn encode_instruction(instruction: &Instruction) -> Result<EncodedProgram, EncodeError> {
    let mut words = Vec::new();
    match instruction {
        Instruction::Fadd { dst, lhs, rhs } => {
            words.push(0x1e60_2800 | (rd(*rhs) << 16) | (rd(*lhs) << 5) | rd(*dst));
        }
        Instruction::Fsub { dst, lhs, rhs } => {
            words.push(0x1e60_3800 | (rd(*rhs) << 16) | (rd(*lhs) << 5) | rd(*dst));
        }
        Instruction::Fmul { dst, lhs, rhs } => {
            words.push(0x1e60_0800 | (rd(*rhs) << 16) | (rd(*lhs) << 5) | rd(*dst));
        }
        Instruction::Fdiv { dst, lhs, rhs } => {
            words.push(0x1e60_1800 | (rd(*rhs) << 16) | (rd(*lhs) << 5) | rd(*dst));
        }
        Instruction::Fmin { dst, lhs, rhs } => {
            words.push(0x1e60_5800 | (rd(*rhs) << 16) | (rd(*lhs) << 5) | rd(*dst));
        }
        Instruction::Fmax { dst, lhs, rhs } => {
            words.push(0x1e60_4800 | (rd(*rhs) << 16) | (rd(*lhs) << 5) | rd(*dst));
        }
        Instruction::Fabs { dst, src } => words.push(0x1e60_c000 | (rd(*src) << 5) | rd(*dst)),
        Instruction::Fneg { dst, src } => words.push(0x1e61_4000 | (rd(*src) << 5) | rd(*dst)),
        Instruction::Fsqrt { dst, src } => words.push(0x1e61_c000 | (rd(*src) << 5) | rd(*dst)),
        Instruction::Frintn { dst, src } => words.push(0x1e64_4000 | (rd(*src) << 5) | rd(*dst)),
        Instruction::Frintp { dst, src } => words.push(0x1e64_c000 | (rd(*src) << 5) | rd(*dst)),
        Instruction::Frintm { dst, src } => words.push(0x1e65_4000 | (rd(*src) << 5) | rd(*dst)),
        Instruction::Frintz { dst, src } => words.push(0x1e65_c000 | (rd(*src) << 5) | rd(*dst)),
        Instruction::Fcmp { lhs, rhs } => {
            words.push(0x1e60_2000 | (rd(*rhs) << 16) | (rd(*lhs) << 5));
        }
        Instruction::FcmpZero { src } => words.push(0x1e60_2008 | (rd(*src) << 5)),
        Instruction::Cset { dst, condition } => {
            words.push(0x1a9f_07e0 | (cond_code(inverted(*condition)) << 12) | gd(*dst));
        }
        Instruction::Csel {
            dst,
            then,
            otherwise,
            condition,
        } => {
            words.push(
                0x1a80_0000
                    | (gd(*otherwise) << 16)
                    | (cond_code(*condition) << 12)
                    | (gd(*then) << 5)
                    | gd(*dst),
            );
        }
        Instruction::MovImm32 { dst, value } => {
            words.extend(mov_sequence(u64::from(*value), false, *dst));
        }
        Instruction::MovImm64 { dst, value } => {
            words.extend(mov_sequence(*value, true, *dst));
        }
        Instruction::FmovZero { dst } => words.push(0x9e67_03e0 | rd(*dst)),
        Instruction::FmovBits { dst, bits } => {
            words.extend(mov_sequence(*bits, true, Gpr(16)));
            words.push(0x9e67_0000 | (16 << 5) | rd(*dst));
        }
        Instruction::FmovFromGpr { dst, src } => {
            words.push(0x9e67_0000 | (gd(*src) << 5) | rd(*dst));
        }
        Instruction::FmovToGpr { dst, src } => {
            words.push(0x9e66_0000 | (rd(*src) << 5) | gd(*dst));
        }
        Instruction::Lsr64 { dst, src, shift } => {
            let shift = shift & 63;
            words.push(0xd340_0000 | (shift << 16) | (63 << 10) | (gd(*src) << 5) | gd(*dst));
        }
        Instruction::Scvtf32 { dst, src } => words.push(0x1e62_0000 | (gd(*src) << 5) | rd(*dst)),
        Instruction::Ucvtf32 { dst, src } => words.push(0x1e63_0000 | (gd(*src) << 5) | rd(*dst)),
        Instruction::Scvtf64 { dst, src } => words.push(0x9e62_0000 | (gd(*src) << 5) | rd(*dst)),
        Instruction::Ucvtf64 { dst, src } => words.push(0x9e63_0000 | (gd(*src) << 5) | rd(*dst)),
        Instruction::Fcvtzs32 { dst, src } => words.push(0x1e78_0000 | (rd(*src) << 5) | gd(*dst)),
        Instruction::Fcvtzs64 { dst, src } => words.push(0x9e78_0000 | (rd(*src) << 5) | gd(*dst)),
        Instruction::Fcvtzu32 { dst, src } => words.push(0x1e79_0000 | (rd(*src) << 5) | gd(*dst)),
        Instruction::Fcvtzu64 { dst, src } => words.push(0x9e79_0000 | (rd(*src) << 5) | gd(*dst)),
        Instruction::Fjcvtzs { dst, src } => words.push(0x1e7e_0000 | (rd(*src) << 5) | gd(*dst)),
        Instruction::Mov32 { dst, src } => words.push(0x2a00_03e0 | (gd(*src) << 16) | gd(*dst)),
        Instruction::Mov64 { dst, src } => words.push(0xaa00_03e0 | (gd(*src) << 16) | gd(*dst)),
        Instruction::FmovFpr { dst, src } => words.push(0x1e60_4000 | (rd(*src) << 5) | rd(*dst)),
        Instruction::LoadFrame32 { dst, slot } => {
            words.push(frame_word(true, false, false, dst.0, *slot)?)
        }
        Instruction::LoadFrame64 { dst, slot } => {
            words.push(frame_word(true, false, true, dst.0, *slot)?)
        }
        Instruction::LoadFrameFpr { dst, slot } => {
            words.push(frame_word(true, true, true, dst.0, *slot)?)
        }
        Instruction::StoreFrame32 { src, slot } => {
            words.push(frame_word(false, false, false, src.0, *slot)?)
        }
        Instruction::StoreFrame64 { src, slot } => {
            words.push(frame_word(false, false, true, src.0, *slot)?)
        }
        Instruction::StoreFrameFpr { src, slot } => {
            words.push(frame_word(false, true, true, src.0, *slot)?)
        }
        Instruction::Sxtw { dst, src } => words.push(0x9340_7c00 | (gd(*src) << 5) | gd(*dst)),
        Instruction::Add32 { dst, lhs, rhs } => {
            words.push(0x0b00_0000 | (gd(*rhs) << 16) | (gd(*lhs) << 5) | gd(*dst));
        }
        Instruction::Sub32 { dst, lhs, rhs } => {
            words.push(0x4b00_0000 | (gd(*rhs) << 16) | (gd(*lhs) << 5) | gd(*dst));
        }
        Instruction::Mul32 { dst, lhs, rhs } => {
            words.push(0x1b00_0000 | (gd(*rhs) << 16) | (31 << 10) | (gd(*lhs) << 5) | gd(*dst));
        }
        Instruction::Neg32 { dst, src } => {
            words.push(0x4b00_0000 | (gd(*src) << 16) | (31 << 5) | gd(*dst));
        }
        Instruction::And32 { dst, lhs, rhs } => {
            words.push(0x0a00_0000 | (gd(*rhs) << 16) | (gd(*lhs) << 5) | gd(*dst));
        }
        Instruction::Eor32 { dst, lhs, rhs } => {
            words.push(0x4a00_0000 | (gd(*rhs) << 16) | (gd(*lhs) << 5) | gd(*dst));
        }
        Instruction::Tst32 { lhs, rhs } => {
            words.push(0x6a00_001f | (gd(*rhs) << 16) | (gd(*lhs) << 5));
        }
        Instruction::Lsl32 { dst, src, shift } => {
            let shift = shift & 31;
            words.push(
                0x5300_0000
                    | (((32 - shift) & 31) << 16)
                    | ((31 - shift) << 10)
                    | (gd(*src) << 5)
                    | gd(*dst),
            );
        }
        Instruction::Asr32 { dst, src, shift } => {
            let shift = shift & 31;
            words.push(0x1300_0000 | (shift << 16) | (31 << 10) | (gd(*src) << 5) | gd(*dst));
        }
        Instruction::Add64 { dst, lhs, rhs } => {
            words.push(0x8b00_0000 | (gd(*rhs) << 16) | (gd(*lhs) << 5) | gd(*dst));
        }
        Instruction::Sub64 { dst, lhs, rhs } => {
            words.push(0xcb00_0000 | (gd(*rhs) << 16) | (gd(*lhs) << 5) | gd(*dst));
        }
        Instruction::Cmp32 { lhs, rhs } => {
            words.push(0x6b00_0000 | (gd(*rhs) << 16) | (gd(*lhs) << 5) | 31);
        }
        Instruction::Cmp64 { lhs, rhs } => {
            words.push(0xeb00_0000 | (gd(*rhs) << 16) | (gd(*lhs) << 5) | 31);
        }
        Instruction::B { .. } | Instruction::Bcond { .. } | Instruction::BailoutIf(_) => {}
        Instruction::Call { .. } => {}
        Instruction::Label(_) => {}
    }
    Ok(EncodedProgram {
        words,
        relocations: Vec::new(),
        labels: BTreeMap::new(),
        bailout_offset: None,
        bailout_offsets: BTreeMap::new(),
        call_stubs: BTreeMap::new(),
    })
}

/// Encodes a sequence, resolves labels and records bounded relocations.
pub fn encode(code: &[Instruction]) -> Result<EncodedProgram, EncodeError> {
    let mut offsets = Vec::with_capacity(code.len() + 1);
    let mut cursor = 0usize;
    let mut labels = BTreeMap::new();
    let mut bailout_kinds = std::collections::BTreeSet::new();
    let mut call_builtins = std::collections::BTreeSet::new();
    for instruction in code {
        if cursor > MAX_PROGRAM_WORDS {
            return Err(EncodeError::TooManyWords);
        }
        offsets.push(cursor);
        if let Instruction::Label(id) = instruction
            && labels.insert(*id, cursor).is_some()
        {
            return Err(EncodeError::DuplicateLabel(*id));
        }
        if let Instruction::BailoutIf(plan) = instruction {
            bailout_kinds.insert(plan.kind);
        }
        if let Instruction::Call { builtin } = instruction {
            call_builtins.insert(*builtin);
        }
        cursor += instruction_words(instruction);
    }
    offsets.push(cursor);
    let instruction_words_end = cursor;
    let mut bailout_offsets = BTreeMap::new();
    for kind in bailout_kinds {
        bailout_offsets.insert(kind, cursor);
        cursor += 1;
    }
    let mut call_stubs = BTreeMap::new();
    for builtin in call_builtins {
        call_stubs.insert(builtin, cursor);
        cursor += 1;
    }
    let bailout_offset = bailout_offsets.values().next().copied();
    if cursor > MAX_PROGRAM_WORDS {
        return Err(EncodeError::TooManyWords);
    }

    let mut words = Vec::with_capacity(cursor);
    let mut relocations = Vec::new();
    for (index, instruction) in code.iter().enumerate() {
        let at = offsets[index];
        match instruction {
            Instruction::Label(_) => {}
            Instruction::B { target } => {
                let to = *labels
                    .get(target)
                    .ok_or(EncodeError::UnknownLabel(*target))?;
                let offset = to as i32 - at as i32;
                let word = encode_branch(BranchKind::B, offset)?;
                words.push(word);
                relocations.push(Relocation {
                    word_index: at,
                    label: *target,
                    kind: BranchKind::B,
                    offset,
                });
            }
            Instruction::Bcond { condition, target } => {
                let to = *labels
                    .get(target)
                    .ok_or(EncodeError::UnknownLabel(*target))?;
                let offset = to as i32 - at as i32;
                let word = encode_branch(BranchKind::Bcond(*condition), offset)?;
                words.push(word);
                relocations.push(Relocation {
                    word_index: at,
                    label: *target,
                    kind: BranchKind::Bcond(*condition),
                    offset,
                });
            }
            Instruction::Call { builtin } => {
                let to = *call_stubs.get(builtin).expect("call stub exists");
                let offset = to as i32 - at as i32;
                let word = encode_branch(BranchKind::Call(*builtin), offset)?;
                words.push(word);
                relocations.push(Relocation {
                    word_index: at,
                    label: u32::MAX,
                    kind: BranchKind::Call(*builtin),
                    offset,
                });
            }
            Instruction::BailoutIf(plan) => {
                let to = *bailout_offsets
                    .get(&plan.kind)
                    .expect("bailout stub exists");
                let offset = to as i32 - at as i32;
                let word = encode_branch(BranchKind::Bailout(plan.kind), offset)?;
                words.push(word);
                relocations.push(Relocation {
                    word_index: at,
                    label: u32::MAX,
                    kind: BranchKind::Bailout(plan.kind),
                    offset,
                });
            }
            _ => words.extend(encode_instruction(instruction)?.words),
        }
    }
    if words.len() != instruction_words_end {
        return Err(EncodeError::TooManyWords);
    }
    // One `ret` trampoline per distinct bailout kind, in sorted order.
    words.extend(std::iter::repeat_n(
        0xd65f_03c0,
        bailout_offsets.len() + call_stubs.len(),
    ));
    if words.len() != cursor {
        return Err(EncodeError::TooManyWords);
    }
    Ok(EncodedProgram {
        words,
        relocations,
        labels,
        bailout_offset,
        bailout_offsets,
        call_stubs,
    })
}

fn sign_extend(value: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((value << shift) as i32) >> shift
}

/// Independently decodes one supported word.
pub fn decode_word(word: u32) -> Result<DecodedWord, DecodeError> {
    if word == 0xd65f_03c0 {
        return Ok(DecodedWord::Ret);
    }
    let frame_base = word & 0xffc0_0000;
    if matches!(
        frame_base,
        0xb940_0000 | 0xb900_0000 | 0xf940_0000 | 0xf900_0000 | 0xfd40_0000 | 0xfd00_0000
    ) {
        if ((word >> 5) & 31) != 28 {
            return Err(DecodeError::UnknownWord(word));
        }
        let load = matches!(frame_base, 0xb940_0000 | 0xf940_0000 | 0xfd40_0000);
        let fpr = matches!(frame_base, 0xfd40_0000 | 0xfd00_0000);
        let wide = fpr || matches!(frame_base, 0xf940_0000 | 0xf900_0000);
        let immediate = (word >> 10) & 0xfff;
        if !wide && !immediate.is_multiple_of(2) {
            return Err(DecodeError::UnknownWord(word));
        }
        let slot = if wide { immediate } else { immediate / 2 };
        return Ok(DecodedWord::Frame {
            load,
            fpr,
            wide,
            register: (word & 31) as u8,
            slot,
        });
    }
    if word & 0xfc00_0000 == 0x1400_0000 {
        return Ok(DecodedWord::B {
            offset: sign_extend(word & 0x03ff_ffff, 26),
        });
    }
    if word & 0xfc00_0000 == 0x9400_0000 {
        return Ok(DecodedWord::Bl {
            offset: sign_extend(word & 0x03ff_ffff, 26),
        });
    }
    if word & 0xff00_0010 == 0x5400_0000 {
        let condition = condition_from_code(word).ok_or(DecodeError::UnknownWord(word))?;
        return Ok(DecodedWord::Bcond {
            condition,
            offset: sign_extend((word >> 5) & 0x7ffff, 19),
        });
    }
    if word & 0x7f80_0000 == 0x5280_0000 {
        return Ok(DecodedWord::MovZ {
            dst: Gpr((word & 31) as u8),
            imm16: ((word >> 5) & 0xffff) as u16,
            shift: ((word >> 21) & 3) * 16,
            is64: word & 0x8000_0000 != 0,
        });
    }
    if word & 0x7f80_0000 == 0x7280_0000 {
        return Ok(DecodedWord::MovK {
            dst: Gpr((word & 31) as u8),
            imm16: ((word >> 5) & 0xffff) as u16,
            shift: ((word >> 21) & 3) * 16,
            is64: word & 0x8000_0000 != 0,
        });
    }
    if word & 0xffe0_ffe0 == 0x2a00_03e0 {
        return Ok(DecodedWord::Instruction(Instruction::Mov32 {
            dst: Gpr((word & 31) as u8),
            src: Gpr(((word >> 16) & 31) as u8),
        }));
    }
    if word & 0xffe0_ffe0 == 0xaa00_03e0 {
        return Ok(DecodedWord::Instruction(Instruction::Mov64 {
            dst: Gpr((word & 31) as u8),
            src: Gpr(((word >> 16) & 31) as u8),
        }));
    }
    if word & 0xffff_fc00 == 0x9340_7c00 {
        return Ok(DecodedWord::Instruction(Instruction::Sxtw {
            dst: Gpr((word & 31) as u8),
            src: Gpr(((word >> 5) & 31) as u8),
        }));
    }
    // `neg` is an alias of `sub` with `xzr` as the first source.
    if word & 0xffe0_ffe0 == 0x4b00_03e0 {
        return Ok(DecodedWord::Instruction(Instruction::Neg32 {
            dst: Gpr((word & 31) as u8),
            src: Gpr(((word >> 16) & 31) as u8),
        }));
    }
    let integer = match word & 0xffe0_0000 {
        0x0b00_0000 => Some(Instruction::Add32 {
            dst: Gpr((word & 31) as u8),
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }),
        0x4b00_0000 => Some(Instruction::Sub32 {
            dst: Gpr((word & 31) as u8),
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }),
        0x1b00_0000 => Some(Instruction::Mul32 {
            dst: Gpr((word & 31) as u8),
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }),
        0x0a00_0000 => Some(Instruction::And32 {
            dst: Gpr((word & 31) as u8),
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }),
        0x4a00_0000 => Some(Instruction::Eor32 {
            dst: Gpr((word & 31) as u8),
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }),
        0x8b00_0000 => Some(Instruction::Add64 {
            dst: Gpr((word & 31) as u8),
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }),
        0xcb00_0000 => Some(Instruction::Sub64 {
            dst: Gpr((word & 31) as u8),
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }),
        _ => None,
    };
    if let Some(instruction) = integer {
        return Ok(DecodedWord::Instruction(instruction));
    }
    let masked = word & 0xffe0_fc00;
    let instruction = match masked {
        0x1e60_2800 => Some(Instruction::Fadd {
            dst: Fpr((word & 31) as u8),
            lhs: Fpr(((word >> 5) & 31) as u8),
            rhs: Fpr(((word >> 16) & 31) as u8),
        }),
        0x1e60_3800 => Some(Instruction::Fsub {
            dst: Fpr((word & 31) as u8),
            lhs: Fpr(((word >> 5) & 31) as u8),
            rhs: Fpr(((word >> 16) & 31) as u8),
        }),
        0x1e60_0800 => Some(Instruction::Fmul {
            dst: Fpr((word & 31) as u8),
            lhs: Fpr(((word >> 5) & 31) as u8),
            rhs: Fpr(((word >> 16) & 31) as u8),
        }),
        0x1e60_1800 => Some(Instruction::Fdiv {
            dst: Fpr((word & 31) as u8),
            lhs: Fpr(((word >> 5) & 31) as u8),
            rhs: Fpr(((word >> 16) & 31) as u8),
        }),
        0x1e60_5800 => Some(Instruction::Fmin {
            dst: Fpr((word & 31) as u8),
            lhs: Fpr(((word >> 5) & 31) as u8),
            rhs: Fpr(((word >> 16) & 31) as u8),
        }),
        0x1e60_4800 => Some(Instruction::Fmax {
            dst: Fpr((word & 31) as u8),
            lhs: Fpr(((word >> 5) & 31) as u8),
            rhs: Fpr(((word >> 16) & 31) as u8),
        }),
        _ => None,
    };
    if let Some(instruction) = instruction {
        return Ok(DecodedWord::Instruction(instruction));
    }
    let conversion_mask = word & 0xffff_fc00;
    let conversion = match conversion_mask {
        0x1e60_4000 => Some(Instruction::FmovFpr {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x9e66_0000 => Some(Instruction::FmovToGpr {
            dst: Gpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x9e67_0000 => {
            let src = Gpr(((word >> 5) & 31) as u8);
            Some(if src.0 == 31 {
                Instruction::FmovZero {
                    dst: Fpr((word & 31) as u8),
                }
            } else {
                Instruction::FmovFromGpr {
                    dst: Fpr((word & 31) as u8),
                    src,
                }
            })
        }
        0x1e62_0000 => Some(Instruction::Scvtf32 {
            dst: Fpr((word & 31) as u8),
            src: Gpr(((word >> 5) & 31) as u8),
        }),
        0x9e62_0000 => Some(Instruction::Scvtf64 {
            dst: Fpr((word & 31) as u8),
            src: Gpr(((word >> 5) & 31) as u8),
        }),
        0x1e63_0000 => Some(Instruction::Ucvtf32 {
            dst: Fpr((word & 31) as u8),
            src: Gpr(((word >> 5) & 31) as u8),
        }),
        0x9e63_0000 => Some(Instruction::Ucvtf64 {
            dst: Fpr((word & 31) as u8),
            src: Gpr(((word >> 5) & 31) as u8),
        }),
        0x1e78_0000 => Some(Instruction::Fcvtzs32 {
            dst: Gpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x9e78_0000 => Some(Instruction::Fcvtzs64 {
            dst: Gpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x1e79_0000 => Some(Instruction::Fcvtzu32 {
            dst: Gpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x9e79_0000 => Some(Instruction::Fcvtzu64 {
            dst: Gpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x1e7e_0000 => Some(Instruction::Fjcvtzs {
            dst: Gpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        _ => None,
    };
    if let Some(instruction) = conversion {
        return Ok(DecodedWord::Instruction(instruction));
    }
    let unary_mask = word & 0xffff_fc00;
    let unary = match unary_mask {
        0x1e60_c000 => Some(Instruction::Fabs {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x1e61_4000 => Some(Instruction::Fneg {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x1e61_c000 => Some(Instruction::Fsqrt {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x1e64_4000 => Some(Instruction::Frintn {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x1e64_c000 => Some(Instruction::Frintp {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x1e65_4000 => Some(Instruction::Frintm {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        0x1e65_c000 => Some(Instruction::Frintz {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        _ => None,
    };
    if let Some(instruction) = unary {
        return Ok(DecodedWord::Instruction(instruction));
    }
    if word & 0xffe0_fc1f == 0x1e60_2000 {
        return Ok(DecodedWord::Instruction(Instruction::Fcmp {
            lhs: Fpr(((word >> 5) & 31) as u8),
            rhs: Fpr(((word >> 16) & 31) as u8),
        }));
    }
    if word & 0xffff_fc1f == 0x1e60_2008 {
        return Ok(DecodedWord::Instruction(Instruction::FcmpZero {
            src: Fpr(((word >> 5) & 31) as u8),
        }));
    }
    if word & 0xffff_0fe0 == 0x1a9f_07e0 {
        let condition =
            condition_from_code((word >> 12) & 0xf).ok_or(DecodeError::UnknownWord(word))?;
        return Ok(DecodedWord::Instruction(Instruction::Cset {
            dst: Gpr((word & 31) as u8),
            condition: inverted(condition),
        }));
    }
    if word & 0xffe0_0c00 == 0x1a80_0000 {
        let condition =
            condition_from_code((word >> 12) & 0xf).ok_or(DecodeError::UnknownWord(word))?;
        return Ok(DecodedWord::Instruction(Instruction::Csel {
            dst: Gpr((word & 31) as u8),
            then: Gpr(((word >> 5) & 31) as u8),
            otherwise: Gpr(((word >> 16) & 31) as u8),
            condition,
        }));
    }
    if word & 0xffe0_fc1f == 0x6a00_001f {
        return Ok(DecodedWord::Instruction(Instruction::Tst32 {
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }));
    }
    if word & 0xffe0_fc1f == 0x6b00_001f {
        return Ok(DecodedWord::Instruction(Instruction::Cmp32 {
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }));
    }
    if word & 0xffe0_fc1f == 0xeb00_001f {
        return Ok(DecodedWord::Instruction(Instruction::Cmp64 {
            lhs: Gpr(((word >> 5) & 31) as u8),
            rhs: Gpr(((word >> 16) & 31) as u8),
        }));
    }
    if word & 0xffc0_0000 == 0x5300_0000 {
        let immr = (word >> 16) & 0x3f;
        return Ok(DecodedWord::Instruction(Instruction::Lsl32 {
            dst: Gpr((word & 31) as u8),
            src: Gpr(((word >> 5) & 31) as u8),
            shift: (32 - immr) & 31,
        }));
    }
    if word & 0xffc0_0000 == 0x1300_0000 {
        return Ok(DecodedWord::Instruction(Instruction::Asr32 {
            dst: Gpr((word & 31) as u8),
            src: Gpr(((word >> 5) & 31) as u8),
            shift: (word >> 16) & 0x3f,
        }));
    }
    if word & 0xffc0_0000 == 0xd340_0000 {
        return Ok(DecodedWord::Instruction(Instruction::Lsr64 {
            dst: Gpr((word & 31) as u8),
            src: Gpr(((word >> 5) & 31) as u8),
            shift: (word >> 16) & 0x3f,
        }));
    }
    Err(DecodeError::UnknownWord(word))
}

pub fn decode(words: &[u32]) -> Result<Vec<DecodedWord>, DecodeError> {
    words.iter().copied().map(decode_word).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_displacements_are_bounded() {
        assert!(encode_branch(BranchKind::B, (1 << 25) - 1).is_ok());
        assert!(encode_branch(BranchKind::B, 1 << 25).is_err());
        assert!(encode_branch(BranchKind::B, -(1 << 25)).is_ok());
        assert!(encode_branch(BranchKind::B, -(1 << 25) - 1).is_err());

        assert!(encode_branch(BranchKind::Bcond(Condition::Eq), (1 << 18) - 1).is_ok());
        assert!(encode_branch(BranchKind::Bcond(Condition::Eq), 1 << 18).is_err());
        assert!(encode_branch(BranchKind::Bailout(BailoutKind::Overflow), -(1 << 18)).is_ok());
        assert!(encode_branch(BranchKind::Bailout(BailoutKind::Overflow), -(1 << 18) - 1).is_err());
    }

    #[test]
    fn duplicate_and_unknown_labels_are_rejected() {
        let duplicate = [Instruction::Label(1), Instruction::Label(1)];
        assert_eq!(encode(&duplicate), Err(EncodeError::DuplicateLabel(1)));
        let unknown = [Instruction::B { target: 9 }];
        assert_eq!(encode(&unknown), Err(EncodeError::UnknownLabel(9)));
    }
}
