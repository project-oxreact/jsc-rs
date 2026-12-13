// SPDX-License-Identifier: BSD-3-Clause
//! Independent decoder for the bytes the Air x86-64 encoder emits. The
//! decoder is deliberately separate from the encoder: it reads the machine
//! stream, resolves `rel32` targets to instruction boundaries, and returns the
//! checked instruction list the bounded model can execute. This makes encoder
//! and decoder meet only through the byte contract.
//!
//! Only the forms this lowering emits are decoded. A prefix, opcode,
//! addressing mode, or branch target outside that set is an explicit error.
//! The decoded list inserts a label before every instruction so a decoded
//! branch can name its target by position.

use super::{
    CallTarget, CmpsdPredicate, Condition, FpOperand, Gpr, GprInst, GprOperand, GprWidth, Label,
    LaneOp, LaneWidth, ShiftCount, ShiftKind, VecCompareKind, VecLogicalOp, VecOperand,
    VecShiftCount, VecShiftKind, Xmm,
};
use std::collections::BTreeMap;

/// Largest byte stream the decoder accepts.
pub const MAX_DECODED_BYTES: usize = 4096;

/// Why a byte stream could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    TooLarge(usize),
    Truncated,
    UnsupportedPrefix(u8),
    UnsupportedOpcode(u8),
    Unsupported(&'static str),
    RipRelative,
    IndexRsp,
    Scale(u8),
    BranchTarget(usize),
    LabelSpace,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(size) => write!(f, "{size} bytes exceeds the decode limit"),
            Self::Truncated => write!(f, "the instruction is truncated"),
            Self::UnsupportedPrefix(prefix) => {
                write!(f, "prefix {prefix:#04x} is not decoded")
            }
            Self::UnsupportedOpcode(opcode) => {
                write!(f, "opcode {opcode:#04x} is not decoded")
            }
            Self::Unsupported(what) => write!(f, "{what} is not decoded"),
            Self::RipRelative => write!(f, "a rip-relative address is not decoded"),
            Self::IndexRsp => write!(f, "rsp is not a valid SIB index"),
            Self::Scale(scale) => write!(f, "SIB scale {scale} is not 1, 2, 4, or 8"),
            Self::BranchTarget(target) => {
                write!(
                    f,
                    "branch target {target:#x} is not an instruction boundary"
                )
            }
            Self::LabelSpace => write!(f, "the decoded label space is exhausted"),
        }
    }
}

impl std::error::Error for DecodeError {}

#[derive(Clone, Copy, Debug, Default)]
struct Rex {
    w: bool,
    r: bool,
    x: bool,
    b: bool,
}

#[derive(Clone, Copy, Debug)]
struct Memory {
    base: Gpr,
    index: Option<Gpr>,
    scale: u8,
    disp: i32,
}

#[derive(Clone, Copy, Debug)]
enum Rm {
    Reg(u8),
    Mem(Memory),
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn done(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn u8(&mut self) -> Result<u8, DecodeError> {
        let byte = *self.bytes.get(self.pos).ok_or(DecodeError::Truncated)?;
        self.pos += 1;
        Ok(byte)
    }

    fn i8(&mut self) -> Result<i32, DecodeError> {
        Ok(i32::from(self.u8()? as i8))
    }

    fn i32(&mut self) -> Result<i32, DecodeError> {
        let end = self.pos.checked_add(4).ok_or(DecodeError::Truncated)?;
        let bytes = self
            .bytes
            .get(self.pos..end)
            .ok_or(DecodeError::Truncated)?;
        self.pos = end;
        Ok(i32::from_le_bytes(bytes.try_into().expect("four bytes")))
    }

    fn u64(&mut self) -> Result<u64, DecodeError> {
        let end = self.pos.checked_add(8).ok_or(DecodeError::Truncated)?;
        let bytes = self
            .bytes
            .get(self.pos..end)
            .ok_or(DecodeError::Truncated)?;
        self.pos = end;
        Ok(u64::from_le_bytes(bytes.try_into().expect("eight bytes")))
    }

    fn gpr(&self, low: u8, high: bool) -> Result<Gpr, DecodeError> {
        let code = low | (u8::from(high) << 3);
        super::gpr_from_index(u32::from(code)).map_err(|_| DecodeError::Unsupported("register"))
    }

    fn xmm(&self, low: u8, high: bool) -> Result<Xmm, DecodeError> {
        let code = low | (u8::from(high) << 3);
        super::xmm_from_index(u32::from(code)).map_err(|_| DecodeError::Unsupported("XMM register"))
    }

    fn modrm(&mut self, rex: Rex) -> Result<(u8, Rm), DecodeError> {
        let byte = self.u8()?;
        let mode = byte >> 6;
        let reg = ((byte >> 3) & 7) | (u8::from(rex.r) << 3);
        let rm_low = byte & 7;
        if mode == 3 {
            return Ok((reg, Rm::Reg(rm_low | (u8::from(rex.b) << 3))));
        }
        let mut base_low = rm_low;
        let mut index = None;
        let mut scale = 1;
        if rm_low == 4 {
            let sib = self.u8()?;
            scale = match sib >> 6 {
                0 => 1,
                1 => 2,
                2 => 4,
                3 => 8,
                _ => unreachable!("two bits"),
            };
            let index_low = (sib >> 3) & 7;
            if index_low == 4 && !rex.x {
                index = None;
            } else {
                index = Some(self.gpr(index_low, rex.x)?);
            }
            base_low = sib & 7;
            if base_low == 5 && mode == 0 {
                return Err(DecodeError::RipRelative);
            }
        } else if rm_low == 5 && mode == 0 {
            return Err(DecodeError::RipRelative);
        }
        let base = self.gpr(base_low, rex.b)?;
        let disp = match mode {
            0 => 0,
            1 => self.i8()?,
            2 => self.i32()?,
            _ => unreachable!("mode 3 handled above"),
        };
        Ok((
            reg,
            Rm::Mem(Memory {
                base,
                index,
                scale,
                disp,
            }),
        ))
    }
}

#[derive(Clone, Copy, Debug)]
enum Pending {
    Inst(GprInst),
    Branch { condition: Condition, target: usize },
    Jump { target: usize },
}

fn width(rex: Rex, prefix16: bool) -> GprWidth {
    if rex.w {
        GprWidth::W64
    } else if prefix16 {
        GprWidth::W16
    } else {
        GprWidth::W32
    }
}

fn condition(low: u8) -> Result<Condition, DecodeError> {
    Ok(match low {
        0x0 => Condition::Overflow,
        0x2 => Condition::Below,
        0x3 => Condition::AboveOrEqual,
        0x4 => Condition::Equal,
        0x5 => Condition::NotEqual,
        0x6 => Condition::BelowOrEqual,
        0x7 => Condition::Above,
        0x8 => Condition::Signed,
        0x9 => Condition::NotSigned,
        0xa => Condition::Parity,
        0xb => Condition::NotParity,
        0xc => Condition::Less,
        0xd => Condition::GreaterOrEqual,
        0xe => Condition::LessOrEqual,
        0xf => Condition::Greater,
        other => return Err(DecodeError::UnsupportedOpcode(other)),
    })
}

fn alu(op: u8) -> Option<AluOp> {
    match op & 7 {
        0 => Some(AluOp::Add),
        1 => Some(AluOp::Or),
        4 => Some(AluOp::And),
        5 => Some(AluOp::Sub),
        6 => Some(AluOp::Xor),
        7 => Some(AluOp::Cmp),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
enum AluOp {
    Add,
    Or,
    And,
    Sub,
    Xor,
    Cmp,
}

fn alu_inst(op: AluOp, width: GprWidth, dst: Gpr, src: GprOperand) -> GprInst {
    match op {
        AluOp::Add => GprInst::Add { width, dst, src },
        AluOp::Or => GprInst::Or { width, dst, src },
        AluOp::And => GprInst::And { width, dst, src },
        AluOp::Sub => GprInst::Sub { width, dst, src },
        AluOp::Xor => GprInst::Xor { width, dst, src },
        AluOp::Cmp => GprInst::Cmp {
            width,
            left: dst,
            right: src,
        },
    }
}

fn memory_load(width: GprWidth, dst: Gpr, memory: Memory) -> GprInst {
    match memory.index {
        Some(index) => GprInst::LoadIndexed {
            width,
            dst,
            base: memory.base,
            index,
            scale: memory.scale,
            disp: memory.disp,
        },
        None => GprInst::Load {
            width,
            dst,
            base: memory.base,
            disp: memory.disp,
        },
    }
}

fn memory_store(width: GprWidth, src: Gpr, memory: Memory) -> GprInst {
    match memory.index {
        Some(index) => GprInst::StoreIndexed {
            width,
            src,
            base: memory.base,
            index,
            scale: memory.scale,
            disp: memory.disp,
        },
        None => GprInst::Store {
            width,
            src,
            base: memory.base,
            disp: memory.disp,
        },
    }
}

fn call_target(memory: Memory) -> Result<CallTarget, DecodeError> {
    match memory.index {
        Some(index) => {
            if !matches!(memory.scale, 1 | 2 | 4 | 8) {
                return Err(DecodeError::Scale(memory.scale));
            }
            Ok(CallTarget::Index {
                base: memory.base,
                index,
                scale: memory.scale,
                disp: memory.disp,
            })
        }
        None => Ok(CallTarget::Addr {
            base: memory.base,
            disp: memory.disp,
        }),
    }
}

fn decode_one(reader: &mut Reader<'_>) -> Result<Pending, DecodeError> {
    let mut rex = Rex::default();
    let mut prefix16 = false;
    let mut prefix_f2 = false;
    let mut prefix_f3 = false;
    loop {
        let Some(&byte) = reader.bytes.get(reader.pos) else {
            return Err(DecodeError::Truncated);
        };
        match byte {
            0x66 => {
                prefix16 = true;
                reader.pos += 1;
            }
            0xf2 => {
                prefix_f2 = true;
                reader.pos += 1;
            }
            0xf3 => {
                prefix_f3 = true;
                reader.pos += 1;
            }
            0x40..=0x4f => {
                rex = Rex {
                    w: byte & 0x08 != 0,
                    r: byte & 0x04 != 0,
                    x: byte & 0x02 != 0,
                    b: byte & 0x01 != 0,
                };
                reader.pos += 1;
            }
            _ => break,
        }
    }
    let opcode = reader.u8()?;
    let pending = match opcode {
        0x50..=0x57 => Pending::Inst(GprInst::Push(reader.gpr(opcode & 7, rex.b)?)),
        0x58..=0x5f => Pending::Inst(GprInst::Pop(reader.gpr(opcode & 7, rex.b)?)),
        0xb8..=0xbf => {
            let dst = reader.gpr(opcode & 7, rex.b)?;
            if rex.w {
                Pending::Inst(GprInst::Move {
                    width: GprWidth::W64,
                    dst,
                    src: GprOperand::Imm(reader.u64()? as i64),
                })
            } else {
                Pending::Inst(GprInst::Move {
                    width: GprWidth::W32,
                    dst,
                    src: GprOperand::Imm(i64::from(reader.i32()?)),
                })
            }
        }
        0x88..=0x8b => {
            let width = if opcode & 1 == 0 {
                GprWidth::W8
            } else {
                width(rex, prefix16)
            };
            let (reg, rm) = reader.modrm(rex)?;
            let register = reader.gpr(reg, false)?;
            let load = opcode & 2 != 0;
            if load && matches!(width, GprWidth::W8 | GprWidth::W16) {
                return Err(DecodeError::Unsupported("a non-extending narrow load"));
            }
            match (load, rm) {
                (true, Rm::Reg(rm)) => Pending::Inst(GprInst::Move {
                    width,
                    dst: register,
                    src: GprOperand::Reg(reader.gpr(rm, false)?),
                }),
                (true, Rm::Mem(memory)) => Pending::Inst(memory_load(width, register, memory)),
                (false, Rm::Reg(rm)) => Pending::Inst(GprInst::Move {
                    width,
                    dst: reader.gpr(rm, false)?,
                    src: GprOperand::Reg(register),
                }),
                (false, Rm::Mem(memory)) => Pending::Inst(memory_store(width, register, memory)),
            }
        }
        0x01 | 0x03 | 0x09 | 0x0b | 0x21 | 0x23 | 0x29 | 0x2b | 0x31 | 0x33 | 0x39 | 0x3b => {
            let width = width(rex, prefix16);
            let (reg, rm) = reader.modrm(rex)?;
            let register = reader.gpr(reg, false)?;
            let Rm::Reg(rm) = rm else {
                return Err(DecodeError::Unsupported("a memory arithmetic operand"));
            };
            let rm_register = reader.gpr(rm, false)?;
            let Some(op) = alu((opcode >> 3) & 7) else {
                return Err(DecodeError::UnsupportedOpcode(opcode));
            };
            Pending::Inst(if opcode & 1 != 0 {
                alu_inst(op, width, rm_register, GprOperand::Reg(register))
            } else {
                alu_inst(op, width, register, GprOperand::Reg(rm_register))
            })
        }
        0x05 | 0x0d | 0x25 | 0x2d | 0x35 | 0x3d => {
            let width = width(rex, prefix16);
            let imm = i64::from(reader.i32()?);
            let Some(op) = alu((opcode >> 3) & 7) else {
                return Err(DecodeError::UnsupportedOpcode(opcode));
            };
            Pending::Inst(alu_inst(op, width, Gpr::Rax, GprOperand::Imm(imm)))
        }
        0x81 | 0x83 => {
            let width = width(rex, prefix16);
            let (reg, rm) = reader.modrm(rex)?;
            let Rm::Reg(rm) = rm else {
                return Err(DecodeError::Unsupported("a memory arithmetic operand"));
            };
            let dst = reader.gpr(rm, false)?;
            let imm = if opcode == 0x83 {
                i64::from(reader.i8()?)
            } else {
                i64::from(reader.i32()?)
            };
            let Some(op) = alu(reg & 7) else {
                return Err(DecodeError::Unsupported("a group-1 opcode"));
            };
            Pending::Inst(alu_inst(op, width, dst, GprOperand::Imm(imm)))
        }
        0x63 => {
            if !rex.w {
                return Err(DecodeError::Unsupported("a non-64-bit movslq"));
            }
            let (reg, rm) = reader.modrm(rex)?;
            let Rm::Mem(memory) = rm else {
                return Err(DecodeError::Unsupported("a register movslq"));
            };
            if memory.index.is_some() {
                return Err(DecodeError::Unsupported("an indexed movslq"));
            }
            Pending::Inst(GprInst::LoadExtend {
                from: GprWidth::W32,
                to: GprWidth::W64,
                sign: true,
                dst: reader.gpr(reg, false)?,
                base: memory.base,
                disp: memory.disp,
            })
        }
        0x69 | 0x6b => {
            let width = width(rex, prefix16);
            let (reg, rm) = reader.modrm(rex)?;
            let Rm::Reg(rm) = rm else {
                return Err(DecodeError::Unsupported("a memory multiply operand"));
            };
            let dst = reader.gpr(reg, false)?;
            let src = reader.gpr(rm, false)?;
            if dst != src {
                return Err(DecodeError::Unsupported("a three-operand multiply"));
            }
            let imm = if opcode == 0x6b {
                i64::from(reader.i8()?)
            } else {
                i64::from(reader.i32()?)
            };
            Pending::Inst(GprInst::Mul {
                width,
                dst,
                src: GprOperand::Imm(imm),
            })
        }
        0x85 => {
            let width = width(rex, prefix16);
            let (reg, rm) = reader.modrm(rex)?;
            let Rm::Reg(rm) = rm else {
                return Err(DecodeError::Unsupported("a memory test operand"));
            };
            Pending::Inst(GprInst::Test {
                width,
                left: reader.gpr(rm, false)?,
                right: reader.gpr(reg, false)?,
            })
        }
        0xf7 => {
            let width = width(rex, prefix16);
            let (reg, rm) = reader.modrm(rex)?;
            let Rm::Reg(rm) = rm else {
                return Err(DecodeError::Unsupported("a memory group-3 operand"));
            };
            let divisor = reader.gpr(rm, false)?;
            match reg & 7 {
                2 => Pending::Inst(GprInst::Not {
                    width,
                    dst: divisor,
                }),
                3 => Pending::Inst(GprInst::Neg {
                    width,
                    dst: divisor,
                }),
                6 => Pending::Inst(GprInst::RawDivide {
                    width,
                    signed: false,
                    divisor,
                }),
                7 => Pending::Inst(GprInst::RawDivide {
                    width,
                    signed: true,
                    divisor,
                }),
                _ => return Err(DecodeError::Unsupported("a group-3 opcode")),
            }
        }
        0xff => {
            let (reg, rm) = reader.modrm(rex)?;
            if reg & 7 != 2 {
                return Err(DecodeError::Unsupported("a group-5 opcode"));
            }
            match rm {
                Rm::Reg(rm) => {
                    Pending::Inst(GprInst::Call(CallTarget::Reg(reader.gpr(rm, false)?)))
                }
                Rm::Mem(memory) => Pending::Inst(GprInst::Call(call_target(memory)?)),
            }
        }
        0xc1 | 0xd1 | 0xd3 => {
            let width = width(rex, prefix16);
            let (reg, rm) = reader.modrm(rex)?;
            let Rm::Reg(rm) = rm else {
                return Err(DecodeError::Unsupported("a memory shift operand"));
            };
            let dst = reader.gpr(rm, false)?;
            let kind = match reg & 7 {
                4 => ShiftKind::Left,
                5 => ShiftKind::RightLogical,
                7 => ShiftKind::RightArithmetic,
                _ => return Err(DecodeError::Unsupported("a shift group opcode")),
            };
            let count = match opcode {
                0xc1 => ShiftCount::Imm(reader.u8()?),
                0xd1 => ShiftCount::Imm(1),
                0xd3 => ShiftCount::Cl,
                _ => unreachable!(),
            };
            Pending::Inst(GprInst::Shift {
                width,
                kind,
                count,
                dst,
            })
        }
        0x0f => {
            let second = reader.u8()?;
            match second {
                0x80..=0x8f => {
                    let condition = condition(second & 0xf)?;
                    let disp = reader.i32()?;
                    let next = reader.pos;
                    let target = (next as i64)
                        .checked_add(i64::from(disp))
                        .ok_or(DecodeError::BranchTarget(next))?;
                    let target =
                        usize::try_from(target).map_err(|_| DecodeError::BranchTarget(next))?;
                    Pending::Branch { condition, target }
                }
                0xaf => {
                    let width = width(rex, prefix16);
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Reg(rm) = rm else {
                        return Err(DecodeError::Unsupported("a memory multiply operand"));
                    };
                    Pending::Inst(GprInst::Mul {
                        width,
                        dst: reader.gpr(reg, false)?,
                        src: GprOperand::Reg(reader.gpr(rm, false)?),
                    })
                }
                0xb6 | 0xb7 => {
                    let from = if second == 0xb6 {
                        GprWidth::W8
                    } else {
                        GprWidth::W16
                    };
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Mem(memory) = rm else {
                        return Err(DecodeError::Unsupported("a register movzx"));
                    };
                    let dst = reader.gpr(reg, false)?;
                    if memory.index.is_some() {
                        return Err(DecodeError::Unsupported("an indexed extension load"));
                    }
                    Pending::Inst(GprInst::LoadExtend {
                        from,
                        to: if rex.w { GprWidth::W64 } else { GprWidth::W32 },
                        sign: false,
                        dst,
                        base: memory.base,
                        disp: memory.disp,
                    })
                }
                0xbe | 0xbf => {
                    let from = if second == 0xbe {
                        GprWidth::W8
                    } else {
                        GprWidth::W16
                    };
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Mem(memory) = rm else {
                        return Err(DecodeError::Unsupported("a register movsx"));
                    };
                    if memory.index.is_some() {
                        return Err(DecodeError::Unsupported("an indexed extension load"));
                    }
                    Pending::Inst(GprInst::LoadExtend {
                        from,
                        to: if rex.w { GprWidth::W64 } else { GprWidth::W32 },
                        sign: true,
                        dst: reader.gpr(reg, false)?,
                        base: memory.base,
                        disp: memory.disp,
                    })
                }
                0x6f | 0x7f => {
                    let aligned = if prefix_f3 {
                        false
                    } else if prefix16 {
                        true
                    } else {
                        return Err(DecodeError::Unsupported("a non-vector SSE move"));
                    };
                    let (reg, rm) = reader.modrm(rex)?;
                    let register = reader.xmm(reg, false)?;
                    if second == 0x6f {
                        let src = match rm {
                            Rm::Reg(rm) => VecOperand::Reg(reader.xmm(rm, false)?),
                            Rm::Mem(memory) => {
                                if let Some(index) = memory.index {
                                    if aligned {
                                        return Err(DecodeError::Unsupported(
                                            "an aligned indexed vector move",
                                        ));
                                    }
                                    return Ok(Pending::Inst(GprInst::VecMoveIndexed {
                                        dst: register,
                                        base: memory.base,
                                        index,
                                        scale: memory.scale,
                                        disp: memory.disp,
                                    }));
                                }
                                VecOperand::Memory {
                                    base: memory.base,
                                    disp: memory.disp,
                                }
                            }
                        };
                        Pending::Inst(GprInst::VecMove {
                            dst: register,
                            src,
                            aligned,
                        })
                    } else {
                        let Rm::Mem(memory) = rm else {
                            return Err(DecodeError::Unsupported("a register vector store"));
                        };
                        if let Some(index) = memory.index {
                            if aligned {
                                return Err(DecodeError::Unsupported(
                                    "an aligned indexed vector store",
                                ));
                            }
                            return Ok(Pending::Inst(GprInst::VecStoreIndexed {
                                src: register,
                                base: memory.base,
                                index,
                                scale: memory.scale,
                                disp: memory.disp,
                            }));
                        }
                        Pending::Inst(GprInst::VecStore {
                            src: register,
                            base: memory.base,
                            disp: memory.disp,
                            aligned,
                        })
                    }
                }
                0xdb | 0xeb | 0xef => {
                    if !prefix16 || prefix_f2 || prefix_f3 {
                        return Err(DecodeError::Unsupported("a non-vector SSE operation"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Reg(rm) = rm else {
                        return Err(DecodeError::Unsupported("a memory vector operand"));
                    };
                    Pending::Inst(match second {
                        0xdb => GprInst::VecLogical {
                            op: VecLogicalOp::And,
                            dst: reader.xmm(reg, false)?,
                            src: reader.xmm(rm, false)?,
                        },
                        0xeb => GprInst::VecLogical {
                            op: VecLogicalOp::Or,
                            dst: reader.xmm(reg, false)?,
                            src: reader.xmm(rm, false)?,
                        },
                        0xef => GprInst::VecLogical {
                            op: VecLogicalOp::Xor,
                            dst: reader.xmm(reg, false)?,
                            src: reader.xmm(rm, false)?,
                        },
                        _ => unreachable!(),
                    })
                }
                0xf8 | 0xf9 | 0xfa | 0xfb | 0xd4 | 0xfc | 0xfd | 0xfe => {
                    if !prefix16 || prefix_f2 || prefix_f3 {
                        return Err(DecodeError::Unsupported("a non-vector SSE operation"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Reg(rm) = rm else {
                        return Err(DecodeError::Unsupported("a memory vector operand"));
                    };
                    let (op, width) = match second {
                        0xf8 => (LaneOp::Sub, LaneWidth::L8),
                        0xf9 => (LaneOp::Sub, LaneWidth::L16),
                        0xfa => (LaneOp::Sub, LaneWidth::L32),
                        0xfb => (LaneOp::Sub, LaneWidth::L64),
                        0xfc => (LaneOp::Add, LaneWidth::L8),
                        0xfd => (LaneOp::Add, LaneWidth::L16),
                        0xfe => (LaneOp::Add, LaneWidth::L32),
                        0xd4 => (LaneOp::Add, LaneWidth::L64),
                        _ => unreachable!(),
                    };
                    Pending::Inst(GprInst::VecLaneArith {
                        op,
                        width,
                        dst: reader.xmm(reg, false)?,
                        src: reader.xmm(rm, false)?,
                    })
                }
                0x10 | 0x11 => {
                    if prefix_f3 {
                        return Err(DecodeError::Unsupported("a scalar-float move"));
                    }
                    if !prefix_f2 {
                        let (reg, rm) = reader.modrm(rex)?;
                        let register = reader.xmm(reg, false)?;
                        if second == 0x10 {
                            let src = match rm {
                                Rm::Reg(rm) => VecOperand::Reg(reader.xmm(rm, false)?),
                                Rm::Mem(memory) => {
                                    if memory.index.is_some() {
                                        return Err(DecodeError::Unsupported(
                                            "an indexed unaligned vector operand",
                                        ));
                                    }
                                    VecOperand::Memory {
                                        base: memory.base,
                                        disp: memory.disp,
                                    }
                                }
                            };
                            return Ok(Pending::Inst(GprInst::UnalignedMove {
                                dst: register,
                                src,
                            }));
                        }
                        let Rm::Mem(memory) = rm else {
                            return Err(DecodeError::Unsupported(
                                "a register unaligned vector store",
                            ));
                        };
                        if memory.index.is_some() {
                            return Err(DecodeError::Unsupported(
                                "an indexed unaligned vector store",
                            ));
                        }
                        return Ok(Pending::Inst(GprInst::UnalignedStore {
                            src: register,
                            base: memory.base,
                            disp: memory.disp,
                        }));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let register = reader.xmm(reg, false)?;
                    if second == 0x10 {
                        let src = match rm {
                            Rm::Reg(rm) => FpOperand::Reg(reader.xmm(rm, false)?),
                            Rm::Mem(memory) => {
                                if memory.index.is_some() {
                                    return Err(DecodeError::Unsupported("an indexed FP operand"));
                                }
                                FpOperand::Memory {
                                    base: memory.base,
                                    disp: memory.disp,
                                }
                            }
                        };
                        Pending::Inst(GprInst::FpMove { dst: register, src })
                    } else {
                        let Rm::Mem(memory) = rm else {
                            return Err(DecodeError::Unsupported("a register FP store"));
                        };
                        if memory.index.is_some() {
                            return Err(DecodeError::Unsupported("an indexed FP store"));
                        }
                        Pending::Inst(GprInst::FpStore {
                            src: register,
                            base: memory.base,
                            disp: memory.disp,
                        })
                    }
                }
                0x2e => {
                    if !prefix16 {
                        return Err(DecodeError::Unsupported("a non-scalar SSE compare"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let left = reader.xmm(reg, false)?;
                    let right = match rm {
                        Rm::Reg(rm) => FpOperand::Reg(reader.xmm(rm, false)?),
                        Rm::Mem(memory) => {
                            if memory.index.is_some() {
                                return Err(DecodeError::Unsupported("an indexed FP operand"));
                            }
                            FpOperand::Memory {
                                base: memory.base,
                                disp: memory.disp,
                            }
                        }
                    };
                    Pending::Inst(GprInst::FpCompare { left, right })
                }
                0x70 => {
                    if !prefix16 || prefix_f2 || prefix_f3 {
                        return Err(DecodeError::Unsupported("a non-vector shuffle"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Reg(rm) = rm else {
                        return Err(DecodeError::Unsupported("a memory vector shuffle"));
                    };
                    Pending::Inst(GprInst::VecShuffle {
                        selector: reader.u8()?,
                        dst: reader.xmm(reg, false)?,
                        src: reader.xmm(rm, false)?,
                    })
                }
                0x74 | 0x75 | 0x76 | 0x64 | 0x65 | 0x66 => {
                    if !prefix16 || prefix_f2 || prefix_f3 {
                        return Err(DecodeError::Unsupported("a non-vector lane compare"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Reg(rm) = rm else {
                        return Err(DecodeError::Unsupported("a memory vector compare"));
                    };
                    let (width, kind) = match second {
                        0x74 => (LaneWidth::L8, VecCompareKind::Eq),
                        0x75 => (LaneWidth::L16, VecCompareKind::Eq),
                        0x76 => (LaneWidth::L32, VecCompareKind::Eq),
                        0x64 => (LaneWidth::L8, VecCompareKind::Gt),
                        0x65 => (LaneWidth::L16, VecCompareKind::Gt),
                        0x66 => (LaneWidth::L32, VecCompareKind::Gt),
                        _ => unreachable!(),
                    };
                    Pending::Inst(GprInst::VecCompare {
                        width,
                        kind,
                        dst: reader.xmm(reg, false)?,
                        src: reader.xmm(rm, false)?,
                    })
                }
                0xc2 => {
                    if !prefix_f2 {
                        return Err(DecodeError::Unsupported("a non-scalar SSE compare write"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let dst = reader.xmm(reg, false)?;
                    let src = match rm {
                        Rm::Reg(rm) => FpOperand::Reg(reader.xmm(rm, false)?),
                        Rm::Mem(memory) => {
                            if memory.index.is_some() {
                                return Err(DecodeError::Unsupported(
                                    "an indexed FP compare operand",
                                ));
                            }
                            FpOperand::Memory {
                                base: memory.base,
                                disp: memory.disp,
                            }
                        }
                    };
                    let predicate = match reader.u8()? & 7 {
                        0 => CmpsdPredicate::Eq,
                        1 => CmpsdPredicate::Lt,
                        2 => CmpsdPredicate::Le,
                        3 => CmpsdPredicate::Unordered,
                        4 => CmpsdPredicate::NotEqual,
                        5 => CmpsdPredicate::NotLess,
                        6 => CmpsdPredicate::NotLessEqual,
                        7 => CmpsdPredicate::Ordered,
                        _ => unreachable!(),
                    };
                    Pending::Inst(GprInst::Cmpsd {
                        predicate,
                        dst,
                        src,
                    })
                }
                0x71..=0x73 => {
                    if !prefix16 || prefix_f2 || prefix_f3 {
                        return Err(DecodeError::Unsupported("a non-vector SSE shift"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Reg(rm) = rm else {
                        return Err(DecodeError::Unsupported("a memory vector shift"));
                    };
                    let width = match second {
                        0x71 => LaneWidth::L16,
                        0x72 => LaneWidth::L32,
                        0x73 => LaneWidth::L64,
                        _ => unreachable!(),
                    };
                    let kind = match reg & 7 {
                        2 => VecShiftKind::RightLogical,
                        4 => VecShiftKind::RightArithmetic,
                        6 => VecShiftKind::Left,
                        _ => {
                            return Err(DecodeError::Unsupported("a vector shift group"));
                        }
                    };
                    Pending::Inst(GprInst::VecShift {
                        width,
                        kind,
                        count: VecShiftCount::Imm(reader.u8()?),
                        dst: reader.xmm(rm, false)?,
                    })
                }
                0xd1 | 0xd2 | 0xd3 | 0xe1 | 0xe2 | 0xf1 | 0xf2 | 0xf3 => {
                    if !prefix16 || prefix_f2 || prefix_f3 {
                        return Err(DecodeError::Unsupported("a non-vector SSE shift"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let Rm::Reg(rm) = rm else {
                        return Err(DecodeError::Unsupported("a memory vector shift count"));
                    };
                    let (width, kind) = match second {
                        0xd1 => (LaneWidth::L16, VecShiftKind::RightLogical),
                        0xd2 => (LaneWidth::L32, VecShiftKind::RightLogical),
                        0xd3 => (LaneWidth::L64, VecShiftKind::RightLogical),
                        0xe1 => (LaneWidth::L16, VecShiftKind::RightArithmetic),
                        0xe2 => (LaneWidth::L32, VecShiftKind::RightArithmetic),
                        0xf1 => (LaneWidth::L16, VecShiftKind::Left),
                        0xf2 => (LaneWidth::L32, VecShiftKind::Left),
                        0xf3 => (LaneWidth::L64, VecShiftKind::Left),
                        _ => unreachable!(),
                    };
                    Pending::Inst(GprInst::VecShift {
                        width,
                        kind,
                        count: VecShiftCount::Xmm(reader.xmm(rm, false)?),
                        dst: reader.xmm(reg, false)?,
                    })
                }
                0x58 | 0x59 | 0x5c | 0x5e => {
                    if !prefix_f2 {
                        return Err(DecodeError::Unsupported("a non-scalar SSE arithmetic"));
                    }
                    let (reg, rm) = reader.modrm(rex)?;
                    let dst = reader.xmm(reg, false)?;
                    let Rm::Reg(rm) = rm else {
                        return Err(DecodeError::Unsupported("a memory FP arithmetic operand"));
                    };
                    let src = reader.xmm(rm, false)?;
                    Pending::Inst(match second {
                        0x58 => GprInst::FpAdd { dst, src },
                        0x59 => GprInst::FpMul { dst, src },
                        0x5c => GprInst::FpSub { dst, src },
                        0x5e => GprInst::FpDiv { dst, src },
                        _ => unreachable!(),
                    })
                }
                _ => return Err(DecodeError::UnsupportedOpcode(second)),
            }
        }
        0xe9 => {
            let disp = reader.i32()?;
            let next = reader.pos;
            let target = (next as i64)
                .checked_add(i64::from(disp))
                .ok_or(DecodeError::BranchTarget(next))?;
            let target = usize::try_from(target).map_err(|_| DecodeError::BranchTarget(next))?;
            Pending::Jump { target }
        }
        0xc3 => Pending::Inst(GprInst::Ret),
        0x99 => Pending::Inst(GprInst::SignExtendRax {
            width: if rex.w { GprWidth::W64 } else { GprWidth::W32 },
        }),
        _ => return Err(DecodeError::UnsupportedOpcode(opcode)),
    };
    Ok(pending)
}

/// Decode one byte stream into the checked instruction list the model runs.
/// Every decoded instruction is preceded by a unique label, so a branch names
/// the boundary it targets.
#[must_use = "decode errors are returned, not logged"]
pub fn decode_program(bytes: &[u8]) -> Result<Vec<GprInst>, DecodeError> {
    if bytes.len() > MAX_DECODED_BYTES {
        return Err(DecodeError::TooLarge(bytes.len()));
    }
    let mut reader = Reader::new(bytes);
    let mut offsets = Vec::new();
    let mut pending = Vec::new();
    while !reader.done() {
        let offset = reader.pos;
        let instruction = decode_one(&mut reader)?;
        if reader.pos <= offset {
            return Err(DecodeError::Truncated);
        }
        offsets.push(offset);
        pending.push(instruction);
    }
    let mut by_offset = BTreeMap::new();
    for (index, offset) in offsets.iter().enumerate() {
        if by_offset.insert(*offset, index).is_some() {
            return Err(DecodeError::BranchTarget(*offset));
        }
    }
    let mut out = Vec::with_capacity(pending.len().saturating_mul(2));
    for (index, instruction) in pending.iter().enumerate() {
        let label = u32::try_from(index).map_err(|_| DecodeError::LabelSpace)?;
        out.push(GprInst::Label(Label(label)));
        match *instruction {
            Pending::Inst(inst) => out.push(inst),
            Pending::Branch { condition, target } => {
                let index = *by_offset
                    .get(&target)
                    .ok_or(DecodeError::BranchTarget(target))?;
                let target = u32::try_from(index).map_err(|_| DecodeError::LabelSpace)?;
                out.push(GprInst::Branch {
                    condition,
                    target: Label(target),
                });
            }
            Pending::Jump { target } => {
                let index = *by_offset
                    .get(&target)
                    .ok_or(DecodeError::BranchTarget(target))?;
                let target = u32::try_from(index).map_err(|_| DecodeError::LabelSpace)?;
                out.push(GprInst::Jump {
                    target: Label(target),
                });
            }
        }
    }
    Ok(out)
}
