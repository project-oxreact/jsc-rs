// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/DFGJITCode.cpp
//   Source/JavaScriptCore/jit/AssemblyHelpers.cpp
//   Source/JavaScriptCore/assembler/MacroAssemblerARM64.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Checked ARM64 numeric call frames: argument banks, overflow stack
//! arguments, callee saves, 16-byte alignment, and emitted prologue/epilogue
//! words. The model is bounded to Int32, Int52 and double arguments/results.

use std::collections::BTreeSet;
use std::fmt;

use super::adapter::Location;
use super::{Fpr, Gpr};

/// Supported numeric argument/result kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    Int32,
    Int52,
    Double,
}

impl ArgKind {
    fn is_float(self) -> bool {
        self == Self::Double
    }
}

/// Where one argument is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgLocation {
    Gpr(Gpr),
    Fpr(Fpr),
    Stack(u32),
}

/// A caller-side value location before marshalling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceLocation {
    Gpr(Gpr),
    Fpr(Fpr),
    Stack(u32),
}

/// A callee-saved register saved by the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CalleeSaved {
    Gpr(Gpr),
    Fpr(Fpr),
}

/// One emitted frame instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameOp {
    StpFpLr,
    LdpFpLr,
    MovFpSp,
    SubSp(u32),
    AddSp(u32),
    StrGpr { src: Gpr, offset: u32 },
    LdrGpr { dst: Gpr, offset: u32 },
    StrFpr { src: Fpr, offset: u32 },
    LdrFpr { dst: Fpr, offset: u32 },
    MovGpr { dst: Gpr, src: Gpr },
    MovFpr { dst: Fpr, src: Fpr },
    Bl { offset: i32 },
    Ret,
}

impl FrameOp {
    pub fn word(self) -> u32 {
        match self {
            Self::StpFpLr => 0xa9bf_7bfd,
            Self::LdpFpLr => 0xa8c1_7bfd,
            Self::MovFpSp => 0x9100_03fd,
            Self::SubSp(imm) => 0xd100_03ff | (imm << 10),
            Self::AddSp(imm) => 0x9100_03ff | (imm << 10),
            Self::StrGpr { src, offset } => {
                0xf900_0000 | (((offset / 8) & 0xfff) << 10) | (31 << 5) | u32::from(src.0)
            }
            Self::LdrGpr { dst, offset } => {
                0xf940_0000 | (((offset / 8) & 0xfff) << 10) | (31 << 5) | u32::from(dst.0)
            }
            Self::StrFpr { src, offset } => {
                0xfd00_0000 | (((offset / 8) & 0xfff) << 10) | (31 << 5) | u32::from(src.0)
            }
            Self::LdrFpr { dst, offset } => {
                0xfd40_0000 | (((offset / 8) & 0xfff) << 10) | (31 << 5) | u32::from(dst.0)
            }
            Self::MovGpr { dst, src } => 0xaa00_03e0 | (u32::from(src.0) << 16) | u32::from(dst.0),
            Self::MovFpr { dst, src } => 0x1e60_4000 | (u32::from(src.0) << 5) | u32::from(dst.0),
            Self::Bl { offset } => 0x9400_0000 | ((offset as u32) & 0x03ff_ffff),
            Self::Ret => 0xd65f_03c0,
        }
    }

    pub fn apple(self) -> String {
        match self {
            Self::StpFpLr => "stp x29, x30, [sp, #-16]!".to_owned(),
            Self::LdpFpLr => "ldp x29, x30, [sp], #16".to_owned(),
            Self::MovFpSp => "mov x29, sp".to_owned(),
            Self::SubSp(imm) => format!("sub sp, sp, #{imm}"),
            Self::AddSp(imm) => format!("add sp, sp, #{imm}"),
            Self::StrGpr { src, offset } => format!("str x{}, [sp, #{}]", src.0, offset),
            Self::LdrGpr { dst, offset } => format!("ldr x{}, [sp, #{}]", dst.0, offset),
            Self::StrFpr { src, offset } => format!("str d{}, [sp, #{}]", src.0, offset),
            Self::LdrFpr { dst, offset } => format!("ldr d{}, [sp, #{}]", dst.0, offset),
            Self::MovGpr { dst, src } => format!("mov x{}, x{}", dst.0, src.0),
            Self::MovFpr { dst, src } => format!("fmov d{}, d{}", dst.0, src.0),
            Self::Bl { offset } => format!("bl #{}", offset * 4),
            Self::Ret => "ret".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameRefusal {
    UnsupportedArgument,
    UnsupportedEffect(String),
    BadCalleeSaved(u8),
    Unaligned(u32),
    OffsetOutOfRange(u32),
    BadResult,
}

impl fmt::Display for FrameRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedArgument => write!(f, "unsupported argument kind"),
            Self::UnsupportedEffect(effect) => write!(f, "effect outside numeric frame: {effect}"),
            Self::BadCalleeSaved(register) => write!(f, "register {register} is not callee-saved"),
            Self::Unaligned(bytes) => write!(f, "frame size {bytes} is not 16-byte aligned"),
            Self::OffsetOutOfRange(offset) => write!(f, "frame offset {offset} is out of range"),
            Self::BadResult => write!(f, "unsupported result kind"),
        }
    }
}

impl std::error::Error for FrameRefusal {}

/// Explicitly reject an effect the numeric frame model does not implement.
pub fn refuse_effect(effect: &str) -> Result<(), FrameRefusal> {
    match effect {
        "int32" | "int52" | "double" | "call" | "return" => Ok(()),
        _ => Err(FrameRefusal::UnsupportedEffect(effect.to_owned())),
    }
}

/// A checked call frame plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallFramePlan {
    pub args: Vec<ArgKind>,
    pub result: Option<ArgKind>,
    pub arg_locations: Vec<ArgLocation>,
    pub result_location: Option<Location>,
    pub callee_saved: Vec<CalleeSaved>,
    pub local_bytes: u32,
    pub stack_arg_bytes: u32,
    pub callee_save_bytes: u32,
    pub frame_bytes: u32,
    pub stack_offset: u32,
    pub prologue: Vec<FrameOp>,
    pub epilogue: Vec<FrameOp>,
    pub setup: Vec<FrameOp>,
}

impl CallFramePlan {
    pub fn new(
        args: Vec<ArgKind>,
        result: Option<ArgKind>,
        callee_saved: Vec<CalleeSaved>,
        local_bytes: u32,
    ) -> Result<Self, FrameRefusal> {
        let local_bytes = align16(local_bytes);
        let mut gpr = 0u8;
        let mut fpr = 0u8;
        let mut stack_count = 0u32;
        let mut arg_locations = Vec::new();
        for arg in &args {
            if arg.is_float() {
                if fpr < 8 {
                    arg_locations.push(ArgLocation::Fpr(Fpr(fpr)));
                    fpr += 1;
                } else {
                    let offset = local_bytes + stack_count * 8;
                    arg_locations.push(ArgLocation::Stack(offset));
                    stack_count += 1;
                }
            } else if gpr < 8 {
                arg_locations.push(ArgLocation::Gpr(Gpr(gpr)));
                gpr += 1;
            } else {
                let offset = local_bytes + stack_count * 8;
                arg_locations.push(ArgLocation::Stack(offset));
                stack_count += 1;
            }
        }
        let stack_arg_bytes = align16(stack_count * 8);
        let callee_save_bytes = callee_saved.len() as u32 * 8;
        let frame_bytes = align16(local_bytes + stack_arg_bytes + callee_save_bytes);
        if frame_bytes > 4096 * 8 {
            return Err(FrameRefusal::Unaligned(frame_bytes));
        }
        for saved in &callee_saved {
            match saved {
                CalleeSaved::Gpr(register) if !(19..=28).contains(&register.0) => {
                    return Err(FrameRefusal::BadCalleeSaved(register.0));
                }
                CalleeSaved::Fpr(register) if !(8..=15).contains(&register.0) => {
                    return Err(FrameRefusal::BadCalleeSaved(register.0));
                }
                _ => {}
            }
        }
        let result_location = result.map(|kind| {
            if kind.is_float() {
                Location::Fpr(Fpr(0))
            } else {
                Location::Gpr(Gpr(0))
            }
        });
        let mut prologue = vec![FrameOp::StpFpLr, FrameOp::MovFpSp];
        if frame_bytes > 0 {
            prologue.push(FrameOp::SubSp(frame_bytes));
        }
        for (index, saved) in callee_saved.iter().enumerate() {
            let offset = local_bytes + stack_arg_bytes + index as u32 * 8;
            prologue.push(match saved {
                CalleeSaved::Gpr(register) => FrameOp::StrGpr {
                    src: *register,
                    offset,
                },
                CalleeSaved::Fpr(register) => FrameOp::StrFpr {
                    src: *register,
                    offset,
                },
            });
        }
        let mut epilogue = Vec::new();
        for (index, saved) in callee_saved.iter().enumerate() {
            let offset = local_bytes + stack_arg_bytes + index as u32 * 8;
            epilogue.push(match saved {
                CalleeSaved::Gpr(register) => FrameOp::LdrGpr {
                    dst: *register,
                    offset,
                },
                CalleeSaved::Fpr(register) => FrameOp::LdrFpr {
                    dst: *register,
                    offset,
                },
            });
        }
        if frame_bytes > 0 {
            epilogue.push(FrameOp::AddSp(frame_bytes));
        }
        epilogue.push(FrameOp::LdpFpLr);
        epilogue.push(FrameOp::Ret);

        let mut setup = Vec::new();
        for location in &arg_locations {
            if let ArgLocation::Stack(offset) = location {
                setup.push(FrameOp::StrGpr {
                    src: Gpr(16),
                    offset: *offset,
                });
            }
        }

        Ok(Self {
            args,
            result,
            arg_locations,
            result_location,
            callee_saved,
            local_bytes,
            stack_arg_bytes,
            callee_save_bytes,
            frame_bytes,
            stack_offset: 0,
            prologue,
            epilogue,
            setup,
        })
    }

    /// Lower argument marshalling to AAPCS64 register/stack targets.
    pub fn marshal(&self, sources: &[SourceLocation]) -> Result<Vec<FrameOp>, FrameRefusal> {
        if sources.len() != self.args.len() {
            return Err(FrameRefusal::UnsupportedArgument);
        }
        let mut stack_stores = Vec::new();
        let mut gpr_moves = Vec::new();
        let mut fpr_moves = Vec::new();
        for ((arg, source), target) in self
            .args
            .iter()
            .zip(sources.iter())
            .zip(self.arg_locations.iter())
        {
            match target {
                ArgLocation::Gpr(dst) => gpr_moves.push((*dst, *source)),
                ArgLocation::Fpr(dst) => fpr_moves.push((*dst, *source)),
                ArgLocation::Stack(offset) => stack_stores.push((*source, *offset, *arg)),
            }
        }
        let destinations: Vec<u32> = stack_stores.iter().map(|(_, offset, _)| *offset).collect();
        for (source, _, _) in &stack_stores {
            if let SourceLocation::Stack(offset) = source
                && destinations.contains(offset)
            {
                return Err(FrameRefusal::UnsupportedArgument);
            }
        }
        let mut out = Vec::new();
        let mut stack_to_stack = 0usize;
        for (source, offset, arg) in stack_stores {
            match source {
                SourceLocation::Gpr(src) if !arg.is_float() => {
                    out.push(FrameOp::StrGpr { src, offset });
                }
                SourceLocation::Fpr(src) if arg.is_float() => {
                    out.push(FrameOp::StrFpr { src, offset });
                }
                SourceLocation::Stack(source_offset) => {
                    stack_to_stack += 1;
                    if stack_to_stack > 1 {
                        return Err(FrameRefusal::UnsupportedArgument);
                    }
                    if arg.is_float() {
                        out.push(FrameOp::LdrFpr {
                            dst: Fpr(16),
                            offset: source_offset,
                        });
                        out.push(FrameOp::StrFpr {
                            src: Fpr(16),
                            offset,
                        });
                    } else {
                        out.push(FrameOp::LdrGpr {
                            dst: Gpr(16),
                            offset: source_offset,
                        });
                        out.push(FrameOp::StrGpr {
                            src: Gpr(16),
                            offset,
                        });
                    }
                }
                _ => return Err(FrameRefusal::UnsupportedArgument),
            }
        }
        out.extend(marshal_gpr_moves(&gpr_moves)?);
        out.extend(marshal_fpr_moves(&fpr_moves)?);
        Ok(out)
    }

    pub fn gpr_is_callee_saved(register: Gpr) -> bool {
        (19..=28).contains(&register.0)
    }

    pub fn fpr_is_callee_saved(register: Fpr) -> bool {
        (8..=15).contains(&register.0)
    }

    pub fn gpr_is_caller_saved(register: Gpr) -> bool {
        register.0 <= 18 || register.0 == 30
    }

    pub fn fpr_is_caller_saved(register: Fpr) -> bool {
        register.0 <= 7 || register.0 >= 16
    }

    pub fn validate(&self) -> Result<(), FrameRefusal> {
        if !self.frame_bytes.is_multiple_of(16) {
            return Err(FrameRefusal::Unaligned(self.frame_bytes));
        }
        for op in self
            .prologue
            .iter()
            .chain(self.epilogue.iter())
            .chain(self.setup.iter())
        {
            match *op {
                FrameOp::StrGpr { offset, .. }
                | FrameOp::LdrGpr { offset, .. }
                | FrameOp::StrFpr { offset, .. }
                | FrameOp::LdrFpr { offset, .. } => {
                    if offset % 8 != 0 || offset >= self.frame_bytes {
                        return Err(FrameRefusal::OffsetOutOfRange(offset));
                    }
                }
                FrameOp::SubSp(imm) | FrameOp::AddSp(imm)
                    if (imm != self.frame_bytes || imm % 16 != 0) =>
                {
                    return Err(FrameRefusal::Unaligned(imm));
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn words(&self) -> Vec<u32> {
        self.prologue
            .iter()
            .chain(self.setup.iter())
            .chain(self.epilogue.iter())
            .map(|op| op.word())
            .collect()
    }

    pub fn apple_assembly(&self) -> Vec<String> {
        self.prologue
            .iter()
            .chain(self.setup.iter())
            .chain(self.epilogue.iter())
            .map(|op| op.apple())
            .collect()
    }

    /// Total aligned frame bytes for a nested call.
    pub fn nested_bytes(&self, child: &Self) -> u32 {
        align16(self.frame_bytes + child.frame_bytes)
    }

    /// Stack offset for a child frame.
    pub fn child_stack_offset(&self) -> u32 {
        align16(self.frame_bytes)
    }
}

fn marshal_gpr_moves(moves: &[(Gpr, SourceLocation)]) -> Result<Vec<FrameOp>, FrameRefusal> {
    let mut pending: Vec<(Gpr, SourceLocation)> = moves
        .iter()
        .copied()
        .filter(|(dst, source)| !matches!(source, SourceLocation::Gpr(src) if src == dst))
        .collect();
    let mut out = Vec::new();
    let used: BTreeSet<u8> = pending.iter().map(|(dst, _)| dst.0).collect();
    let scratch = [Gpr(16), Gpr(17)]
        .into_iter()
        .find(|register| !used.contains(&register.0))
        .ok_or(FrameRefusal::UnsupportedArgument)?;
    while !pending.is_empty() {
        let sources: BTreeSet<Gpr> = pending
            .iter()
            .filter_map(|(_, source)| match source {
                SourceLocation::Gpr(register) => Some(*register),
                _ => None,
            })
            .collect();
        if let Some(index) = pending.iter().position(|(dst, _)| !sources.contains(dst)) {
            let (dst, source) = pending.remove(index);
            match source {
                SourceLocation::Gpr(src) => out.push(FrameOp::MovGpr { dst, src }),
                SourceLocation::Stack(offset) => out.push(FrameOp::LdrGpr { dst, offset }),
                SourceLocation::Fpr(_) => return Err(FrameRefusal::UnsupportedArgument),
            }
            continue;
        }
        let Some(first) = pending
            .iter()
            .copied()
            .find(|(_, source)| matches!(source, SourceLocation::Gpr(_)))
        else {
            return Err(FrameRefusal::UnsupportedArgument);
        };
        let SourceLocation::Gpr(src) = first.1 else {
            return Err(FrameRefusal::UnsupportedArgument);
        };
        out.push(FrameOp::MovGpr { dst: scratch, src });
        for (_, source) in &mut pending {
            if *source == SourceLocation::Gpr(src) {
                *source = SourceLocation::Gpr(scratch);
            }
        }
    }
    Ok(out)
}

fn marshal_fpr_moves(moves: &[(Fpr, SourceLocation)]) -> Result<Vec<FrameOp>, FrameRefusal> {
    let mut pending: Vec<(Fpr, SourceLocation)> = moves
        .iter()
        .copied()
        .filter(|(dst, source)| !matches!(source, SourceLocation::Fpr(src) if src == dst))
        .collect();
    let mut out = Vec::new();
    let used: BTreeSet<u8> = pending.iter().map(|(dst, _)| dst.0).collect();
    let scratch = [Fpr(16), Fpr(17)]
        .into_iter()
        .find(|register| !used.contains(&register.0))
        .ok_or(FrameRefusal::UnsupportedArgument)?;
    while !pending.is_empty() {
        let sources: BTreeSet<Fpr> = pending
            .iter()
            .filter_map(|(_, source)| match source {
                SourceLocation::Fpr(register) => Some(*register),
                _ => None,
            })
            .collect();
        if let Some(index) = pending.iter().position(|(dst, _)| !sources.contains(dst)) {
            let (dst, source) = pending.remove(index);
            match source {
                SourceLocation::Fpr(src) => out.push(FrameOp::MovFpr { dst, src }),
                SourceLocation::Stack(offset) => out.push(FrameOp::LdrFpr { dst, offset }),
                SourceLocation::Gpr(_) => return Err(FrameRefusal::UnsupportedArgument),
            }
            continue;
        }
        let Some(first) = pending
            .iter()
            .copied()
            .find(|(_, source)| matches!(source, SourceLocation::Fpr(_)))
        else {
            return Err(FrameRefusal::UnsupportedArgument);
        };
        let SourceLocation::Fpr(src) = first.1 else {
            return Err(FrameRefusal::UnsupportedArgument);
        };
        out.push(FrameOp::MovFpr { dst: scratch, src });
        for (_, source) in &mut pending {
            if *source == SourceLocation::Fpr(src) {
                *source = SourceLocation::Fpr(scratch);
            }
        }
    }
    Ok(out)
}

pub fn align16(bytes: u32) -> u32 {
    (bytes + 15) & !15
}

/// Independent bounded decoder for the frame words.
pub fn decode_frame_word(word: u32) -> Result<FrameOp, FrameRefusal> {
    match word {
        0xa9bf_7bfd => Ok(FrameOp::StpFpLr),
        0xa8c1_7bfd => Ok(FrameOp::LdpFpLr),
        0x9100_03fd => Ok(FrameOp::MovFpSp),
        0xd65f_03c0 => Ok(FrameOp::Ret),
        _ if word & 0xffc0_0000 == 0xd100_0000 => {
            let imm = (word >> 10) & 0xfff;
            Ok(FrameOp::SubSp(imm))
        }
        _ if word & 0xffc0_0000 == 0x9100_0000 => {
            let imm = (word >> 10) & 0xfff;
            if imm == 0 {
                return Err(FrameRefusal::OffsetOutOfRange(0));
            }
            Ok(FrameOp::AddSp(imm))
        }
        _ if word & 0xffc0_0000 == 0xf900_0000 => {
            let offset = ((word >> 10) & 0xfff) * 8;
            Ok(FrameOp::StrGpr {
                src: Gpr((word & 31) as u8),
                offset,
            })
        }
        _ if word & 0xffc0_0000 == 0xf940_0000 => {
            let offset = ((word >> 10) & 0xfff) * 8;
            Ok(FrameOp::LdrGpr {
                dst: Gpr((word & 31) as u8),
                offset,
            })
        }
        _ if word & 0xffc0_0000 == 0xfd00_0000 => {
            let offset = ((word >> 10) & 0xfff) * 8;
            Ok(FrameOp::StrFpr {
                src: Fpr((word & 31) as u8),
                offset,
            })
        }
        _ if word & 0xffc0_0000 == 0xfd40_0000 => {
            let offset = ((word >> 10) & 0xfff) * 8;
            Ok(FrameOp::LdrFpr {
                dst: Fpr((word & 31) as u8),
                offset,
            })
        }
        _ if word & 0xffe0_ffe0 == 0xaa00_03e0 => Ok(FrameOp::MovGpr {
            dst: Gpr((word & 31) as u8),
            src: Gpr(((word >> 16) & 31) as u8),
        }),
        _ if word & 0xffff_fc00 == 0x1e60_4000 => Ok(FrameOp::MovFpr {
            dst: Fpr((word & 31) as u8),
            src: Fpr(((word >> 5) & 31) as u8),
        }),
        _ if word & 0xfc00_0000 == 0x9400_0000 => {
            let raw = word & 0x03ff_ffff;
            let offset = ((raw << 6) as i32) >> 6;
            Ok(FrameOp::Bl { offset })
        }
        _ => Err(FrameRefusal::OffsetOutOfRange(word)),
    }
}
