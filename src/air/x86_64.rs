// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Linux x86-64 lowering for a small, explicit subset of allocated Air GPR
//! instructions. This module is a pure encoder: it accepts physical registers
//! and resolved stack displacements, reuses the checked Baseline encoders and
//! `rel32` fixup patcher, and never allocates or executes executable memory.
//!
//! Encoding follows the pinned `assembler/X86Assembler.h`,
//! `assembler/MacroAssemblerX86_64.h`, `assembler/X86_64Registers.h`, and
//! `b3/air/AirLowerAfterRegAlloc.cpp`; notices are in `air/WEBKIT-LICENSES`.
//!
//! Covered: register/immediate moves, 32- and 64-bit add and subtract, compares
//! and tests, conditional and unconditional branches, frame-pointer loads and
//! stores, frame entry and leave, ABI calls in register and memory forms, host
//! slow exits, and `ret`. Byte/word widths, multiply, divide, shifts, SIMD,
//! general scaled memory operands, and patchpoints are not representable in
//! this phase; a caller cannot ask for them and silently get different code.
//! A callee form that would need materialization returns
//! [`GprError::Unsupported`]. Labels are resolved after encoding, with
//! duplicate, undefined, and out-of-range fixups rejected. A frame entry
//! requires a 16-byte aligned size that fits a signed 32-bit displacement.
//! The fixture program is assembled with the local GNU assembler and must match
//! byte for byte; `rel32` branches are written with explicit long opcodes in
//! that listing because the assembler otherwise shortens a nearby label.

use crate::air::{AddressBase, Bank, CCallee, FramePlan, StackAddress};
use crate::baseline::x86_64::{AddressError, Condition, Gpr, X86_64Encoder, patch_rel32};
use std::collections::BTreeMap;

mod model;
mod procedure;

pub use model::{MODEL_MAX_STEPS, MODEL_MEMORY_WINDOW, Machine, ModelError};
pub use procedure::{AllocatedInst, Place, ProcedureError, lower_procedure, resolve_tmp};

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

/// Where an ABI call transfers control. The displacement is a signed 32-bit
/// address displacement, not a call site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallTarget {
    Reg(Gpr),
    Addr {
        base: Gpr,
        disp: i32,
    },
    Index {
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    },
}

/// Why control leaves the fast path through an unlinked `rel32` jump. The
/// host links these after emission; an unlinked slow exit is never executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlowExit {
    /// A checked 32-bit arithmetic result does not fit the fast path.
    Int32Overflow,
    /// The operation is deliberately left to the host.
    Host(&'static str),
}

/// One emitted slow-exit jump awaiting a host target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlowBranch {
    pub reason: SlowExit,
    pub branch_offset: usize,
    pub disp32_offset: usize,
    pub next_ip_offset: usize,
    pub target: Option<usize>,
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
    Load {
        width: GprWidth,
        dst: Gpr,
        base: Gpr,
        disp: i32,
    },
    Store {
        width: GprWidth,
        src: Gpr,
        base: Gpr,
        disp: i32,
    },
    /// `push rbp; mov rbp, rsp; sub rsp, frame_size`.
    FrameEnter {
        frame_size: u32,
    },
    /// `mov rsp, rbp; pop rbp`. A `ret` is a separate instruction.
    FrameLeave,
    Call(CallTarget),
    /// Jump to a host slow path that is linked after emission.
    SlowExit(SlowExit),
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
    pub slow_exits: Vec<SlowBranch>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprError {
    Unsupported(&'static str),
    ImmediateOutOfRange,
    DuplicateLabel(u32),
    MissingLabel(u32),
    BranchOutOfRange,
    /// The frame size is not a multiple of the 16-byte stack alignment.
    UnalignedFrame(u32),
    /// The frame size does not fit a signed 32-bit displacement.
    FrameOutOfRange(u32),
    /// A frame plan access index is outside `FramePlan::accesses`.
    MissingAccess(usize),
    /// A base-index call target is not a legal x86-64 address.
    CallAddress(AddressError),
}

impl std::fmt::Display for GprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(what) => write!(f, "{what} is not encoded in this phase"),
            Self::ImmediateOutOfRange => write!(f, "the immediate does not fit its encoding"),
            Self::DuplicateLabel(label) => write!(f, "label {label} is defined twice"),
            Self::MissingLabel(label) => write!(f, "label {label} is not defined"),
            Self::BranchOutOfRange => write!(f, "a rel32 target exceeds the signed range"),
            Self::UnalignedFrame(size) => {
                write!(f, "frame size {size} is not 16-byte aligned")
            }
            Self::FrameOutOfRange(size) => {
                write!(
                    f,
                    "frame size {size} does not fit a signed 32-bit displacement"
                )
            }
            Self::MissingAccess(index) => {
                write!(f, "frame access {index} is outside the resolved plan")
            }
            Self::CallAddress(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for GprError {}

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
    let mut slow_exits = Vec::new();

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
            GprInst::Load {
                width,
                dst,
                base,
                disp,
            } => match width {
                GprWidth::W64 => encoder.movq_mr(disp, base, dst),
                GprWidth::W32 => encoder.movl_mr(disp, base, dst),
            },
            GprInst::Store {
                width,
                src,
                base,
                disp,
            } => match width {
                GprWidth::W64 => encoder.movq_rm(src, disp, base),
                GprWidth::W32 => encoder.movl_rm(src, disp, base),
            },
            GprInst::FrameEnter { frame_size } => {
                if !frame_size.is_multiple_of(16) {
                    return Err(GprError::UnalignedFrame(frame_size));
                }
                let size =
                    i32::try_from(frame_size).map_err(|_| GprError::FrameOutOfRange(frame_size))?;
                encoder.push_r(Gpr::Rbp);
                encoder.movq_rr(Gpr::Rsp, Gpr::Rbp);
                encoder.subq_ir(size, Gpr::Rsp);
            }
            GprInst::FrameLeave => {
                encoder.movq_rr(Gpr::Rbp, Gpr::Rsp);
                encoder.pop_r(Gpr::Rbp);
            }
            GprInst::SlowExit(reason) => {
                let site = encoder.jmp_rel32();
                slow_exits.push(SlowBranch {
                    reason,
                    branch_offset: site.branch_offset,
                    disp32_offset: site.disp32_offset,
                    next_ip_offset: site.next_ip_offset,
                    target: None,
                });
            }
            GprInst::Call(target) => match target {
                CallTarget::Reg(register) => encoder.call_r(register),
                CallTarget::Addr { base, disp } => encoder.call_m(disp, base),
                CallTarget::Index {
                    base,
                    index,
                    scale,
                    disp,
                } => encoder
                    .call_m_index(disp, base, index, scale)
                    .map_err(GprError::CallAddress)?,
            },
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
        slow_exits,
    })
}

impl EncodedGpr {
    /// Whether every emitted slow exit already names a host target.
    #[must_use]
    pub fn is_fully_linked(&self) -> bool {
        self.slow_exits.iter().all(|branch| branch.target.is_some())
    }

    /// Link every slow exit to one host slow-path entry. The displacement is
    /// checked before it is written; on error the bytes and targets are left
    /// unchanged.
    #[must_use = "link errors are returned, not logged"]
    pub fn link_slow_exits(&mut self, target_offset: usize) -> Result<(), GprError> {
        for branch in &mut self.slow_exits {
            patch_rel32(
                &mut self.bytes,
                branch.disp32_offset,
                branch.next_ip_offset,
                target_offset,
            )
            .map_err(|_| GprError::BranchOutOfRange)?;
            branch.target = Some(target_offset);
        }
        Ok(())
    }
}

/// The prologue instruction for a frame plan, or an explicit alignment or
/// displacement error.
#[must_use = "frame entry errors are returned, not logged"]
pub fn frame_enter(frame_size: u32) -> Result<GprInst, GprError> {
    if !frame_size.is_multiple_of(16) {
        return Err(GprError::UnalignedFrame(frame_size));
    }
    if i32::try_from(frame_size).is_err() {
        return Err(GprError::FrameOutOfRange(frame_size));
    }
    Ok(GprInst::FrameEnter { frame_size })
}

/// The matching leave for [`frame_enter`]. Add [`GprInst::Ret`] to return.
#[must_use]
pub const fn frame_leave() -> GprInst {
    GprInst::FrameLeave
}

/// Prologue and leave for one resolved [`FramePlan`]. The frame size includes
/// the outgoing call-argument area and the caller header alignment.
#[must_use = "frame errors are returned, not logged"]
pub fn frame_code(plan: &FramePlan) -> Result<(GprInst, GprInst), GprError> {
    Ok((frame_enter(plan.frame_size)?, frame_leave()))
}

/// Resolve one [`FramePlan`] access to the frame-pointer displacement the
/// encoder accepts. Both x86-64 base kinds use the frame pointer.
#[must_use = "frame access errors are returned, not logged"]
pub fn stack_address(plan: &FramePlan, index: usize) -> Result<StackAddress, GprError> {
    plan.accesses
        .get(index)
        .copied()
        .ok_or(GprError::MissingAccess(index))
}

/// A spill or reload from one resolved access. The caller supplies the access
/// width because [`FramePlan`] records addresses, not widths.
#[must_use]
pub fn stack_load(width: GprWidth, dst: Gpr, address: StackAddress) -> GprInst {
    GprInst::Load {
        width,
        dst,
        base: address_base(address),
        disp: address.offset_from_fp,
    }
}

/// A store into one resolved access.
#[must_use]
pub fn stack_store(width: GprWidth, src: Gpr, address: StackAddress) -> GprInst {
    GprInst::Store {
        width,
        src,
        base: address_base(address),
        disp: address.offset_from_fp,
    }
}

const fn address_base(address: StackAddress) -> Gpr {
    match address.base {
        AddressBase::FramePointer | AddressBase::ExtendedFramePointer => Gpr::Rbp,
    }
}

/// An ABI call from a placed `CCallee`. Only a GP register, a base plus a
/// signed 32-bit displacement, and a legal base-index address are accepted;
/// immediate, big-immediate, and base-less address forms are refused because
/// they need materialization this phase does not emit.
#[must_use = "callee errors are returned, not logged"]
pub fn call_inst(callee: CCallee) -> Result<GprInst, GprError> {
    let register = |tmp: crate::air::Tmp| {
        if tmp.bank != Bank::Gp {
            return Err(GprError::Unsupported("callee bank"));
        }
        gpr_from_index(tmp.index)
    };
    match callee {
        CCallee::Tmp { tmp, width: 8 } => Ok(GprInst::Call(CallTarget::Reg(register(tmp)?))),
        CCallee::Tmp { .. } => Err(GprError::Unsupported("callee width")),
        CCallee::Addr { base, offset } => {
            let base = register(base)?;
            let disp = i32::try_from(offset).map_err(|_| GprError::ImmediateOutOfRange)?;
            Ok(GprInst::Call(CallTarget::Addr { base, disp }))
        }
        CCallee::Index {
            base,
            index,
            scale,
            offset,
        } => {
            let base = register(base)?;
            let index = register(index)?;
            if index == Gpr::Rsp {
                return Err(GprError::CallAddress(AddressError::IndexRegister));
            }
            if !matches!(scale, 1 | 2 | 4 | 8) {
                return Err(GprError::CallAddress(AddressError::Scale { scale }));
            }
            let disp = i32::try_from(offset).map_err(|_| GprError::ImmediateOutOfRange)?;
            Ok(GprInst::Call(CallTarget::Index {
                base,
                index,
                scale,
                disp,
            }))
        }
        CCallee::BigImm { .. } | CCallee::Imm | CCallee::Address => {
            Err(GprError::Unsupported("callee form"))
        }
    }
}

#[cfg(test)]
mod tests;
