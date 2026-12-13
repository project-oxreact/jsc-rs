// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Linux x86-64 lowering for a small, explicit subset of allocated Air GPR
//! instructions. This module is a pure encoder: it accepts physical registers
//! and resolved stack displacements, reuses the checked Baseline encoders and
//! `rel32` fixup patcher, and never allocates or executes executable memory.
//!
//! Arithmetic, register moves, compares, conditional/unconditional branches,
//! frame-pointer loads/stores and `ret` are covered. SIMD, byte/word widths,
//! scaled addressing, calls and patchpoints return an explicit
//! [`GprError::Unsupported`] rather than being guessed. Labels are resolved
//! after encoding, with duplicate, undefined and out-of-range fixups rejected.
//! The fixture program is assembled with the local GNU assembler and must match
//! byte for byte; `rel32` branches are written with explicit long opcodes in
//! that listing because the assembler otherwise shortens a nearby label.

use crate::baseline::x86_64::{Condition, Gpr, X86_64Encoder, patch_rel32};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprWidth {
    W32,
    W64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Label(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprOperand {
    Reg(Gpr),
    Imm(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprInst {
    Label(Label),
    Move {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Add {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Sub {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Cmp {
        width: GprWidth,
        left: Gpr,
        right: GprOperand,
    },
    Test {
        width: GprWidth,
        left: Gpr,
        right: Gpr,
    },
    Load64 {
        dst: Gpr,
        base: Gpr,
        disp: i32,
    },
    Store64 {
        src: Gpr,
        base: Gpr,
        disp: i32,
    },
    Branch {
        condition: Condition,
        target: Label,
    },
    Jump {
        target: Label,
    },
    Ret,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedGpr {
    pub bytes: Vec<u8>,
    pub labels: Vec<(Label, usize)>,
    pub branch_sites: Vec<(Label, usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprError {
    Unsupported(&'static str),
    ImmediateOutOfRange,
    DuplicateLabel(u32),
    MissingLabel(u32),
    BranchOutOfRange,
}

struct Fixup {
    label: Label,
    disp32_offset: usize,
    next_ip_offset: usize,
    branch_offset: usize,
}

pub fn gpr_from_index(index: u32) -> Result<Gpr, GprError> {
    usize::try_from(index)
        .ok()
        .and_then(|index| Gpr::ALL.get(index).copied())
        .ok_or(GprError::Unsupported("physical GPR index"))
}

pub fn encode_gpr(program: &[GprInst]) -> Result<EncodedGpr, GprError> {
    let mut encoder = X86_64Encoder::new();
    let mut labels = BTreeMap::new();
    let mut fixups = Vec::new();

    for inst in program {
        match *inst {
            GprInst::Label(label) => {
                if labels.insert(label, encoder.len()).is_some() {
                    return Err(GprError::DuplicateLabel(label.0));
                }
            }
            GprInst::Move { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.movq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.movl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.movq_i64r(imm as u64, dst),
                (GprWidth::W32, GprOperand::Imm(imm)) => {
                    let imm = i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?;
                    encoder.movl_i32r(imm, dst);
                }
            },
            GprInst::Add { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.addq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.addl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.addq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.addl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
            },
            GprInst::Sub { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.subq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.subl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.subq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.subl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
            },
            GprInst::Cmp { width, left, right } => match (width, right) {
                (GprWidth::W64, GprOperand::Reg(right)) => encoder.cmpq_rr(right, left),
                (GprWidth::W32, GprOperand::Reg(right)) => encoder.cmpl_rr(right, left),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.cmpq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    left,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.cmpl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    left,
                ),
            },
            GprInst::Test { width, left, right } => match width {
                GprWidth::W64 => encoder.testq_rr(right, left),
                GprWidth::W32 => encoder.testl_rr(right, left),
            },
            GprInst::Load64 { dst, base, disp } => encoder.movq_mr(disp, base, dst),
            GprInst::Store64 { src, base, disp } => encoder.movq_rm(src, disp, base),
            GprInst::Branch { condition, target } => {
                let site = encoder.jcc_rel32_cond(condition);
                fixups.push(Fixup {
                    label: target,
                    disp32_offset: site.disp32_offset,
                    next_ip_offset: site.next_ip_offset,
                    branch_offset: site.branch_offset,
                });
            }
            GprInst::Jump { target } => {
                let site = encoder.jmp_rel32();
                fixups.push(Fixup {
                    label: target,
                    disp32_offset: site.disp32_offset,
                    next_ip_offset: site.next_ip_offset,
                    branch_offset: site.branch_offset,
                });
            }
            GprInst::Ret => encoder.ret(),
        }
    }

    let mut bytes = encoder.into_bytes();
    let mut branch_sites = Vec::with_capacity(fixups.len());
    for fixup in fixups {
        let target = *labels
            .get(&fixup.label)
            .ok_or(GprError::MissingLabel(fixup.label.0))?;
        patch_rel32(
            &mut bytes,
            fixup.disp32_offset,
            fixup.next_ip_offset,
            target,
        )
        .map_err(|_| GprError::BranchOutOfRange)?;
        branch_sites.push((fixup.label, fixup.branch_offset, target));
    }
    Ok(EncodedGpr {
        bytes,
        labels: labels.into_iter().collect(),
        branch_sites,
    })
}

#[cfg(test)]
mod tests;
