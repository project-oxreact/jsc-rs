// SPDX-License-Identifier: BSD-3-Clause
//! Select a bounded straight-line B3 procedure into the ARM64 Air subset.
//!
//! The B3 port in this tree has scalar constants, argument registers,
//! arithmetic, comparisons, select, conversions and a return, with
//! straight-line blocks. This selector maps those values to the operations
//! [`super::lower::Procedure`] can allocate and lower. It is deliberately
//! narrow: an opcode or type outside the mapping is an explicit error, not
//! a guessed instruction.
//!
//! Argument registers are precolored to their B3 register numbers, and a
//! return value is moved to `x0`/`d0` before `ret`. The selected procedure
//! can then be allocated with [`Selected::allocate`].

use std::collections::BTreeMap;

use super::lower::{AirBlock, Allocated, LowerError, Op, Procedure};
use super::registers::is_allocatable_gpr;
use crate::air::{AllocateOptions, Bank, Tmp};
use crate::b3::procedure::Procedure as B3Procedure;
use crate::b3::value::{Opcode, Payload, Type, ValueId};

/// A selected procedure and the argument/return register colors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    pub procedure: Procedure,
    pub precolored: BTreeMap<Tmp, u32>,
}

impl Selected {
    /// Default budgets plus the B3 argument and return colors.
    #[must_use]
    pub fn allocate_options(&self) -> AllocateOptions {
        let mut options = self.procedure.allocate_options();
        for (&tmp, &register) in &self.precolored {
            match tmp.bank {
                Bank::Gp => {
                    options.gp.precolored.insert(tmp, register);
                }
                Bank::Fp => {
                    options.fp.precolored.insert(tmp, register);
                }
            }
        }
        options
    }

    /// Allocate and schedule the selected procedure.
    pub fn allocate(&self) -> Result<Allocated, LowerError> {
        super::allocate::allocate_with_options(&self.procedure, self.allocate_options())
    }
}

/// Why a B3 value is outside the selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectError {
    MultipleBlocks(usize),
    MissingReturn,
    ReturnNotLast,
    UnsupportedOpcode(Opcode),
    UnsupportedType(Type),
    MissingValue(ValueId),
    MissingChild(ValueId),
    ShiftNotConstant(ValueId),
}

impl std::fmt::Display for SelectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MultipleBlocks(count) => {
                write!(f, "{count} B3 blocks exceed the straight-line selector")
            }
            Self::MissingReturn => write!(f, "the B3 block has no return"),
            Self::ReturnNotLast => write!(f, "the B3 return is not the last value"),
            Self::UnsupportedOpcode(opcode) => write!(f, "B3 opcode {opcode:?} is not selected"),
            Self::UnsupportedType(ty) => write!(f, "B3 type {ty:?} is not selected"),
            Self::MissingValue(id) => write!(f, "B3 value {} was not selected", id.index()),
            Self::MissingChild(id) => write!(f, "B3 value {} has no child", id.index()),
            Self::ShiftNotConstant(id) => {
                write!(f, "B3 shift count {} is not a constant", id.index())
            }
        }
    }
}

impl std::error::Error for SelectError {}

struct Builder<'a> {
    source: &'a B3Procedure,
    tmps: Vec<Option<Tmp>>,
    arguments: BTreeMap<u32, Tmp>,
    precolored: BTreeMap<Tmp, u32>,
    ops: Vec<Op>,
    next_gp: u32,
    next_fp: u32,
    returned: bool,
}

impl<'a> Builder<'a> {
    fn new(source: &'a B3Procedure) -> Self {
        Self {
            source,
            tmps: vec![None; source.len()],
            arguments: BTreeMap::new(),
            precolored: BTreeMap::new(),
            ops: Vec::new(),
            next_gp: 16,
            next_fp: 0,
            returned: false,
        }
    }

    fn fresh_gp(&mut self) -> Tmp {
        let tmp = Tmp::gp(self.next_gp);
        self.next_gp += 1;
        tmp
    }

    fn fresh_fp(&mut self) -> Tmp {
        let tmp = Tmp::fp(self.next_fp);
        self.next_fp += 1;
        tmp
    }

    fn value(&self, id: ValueId) -> Result<&'a crate::b3::value::Value, SelectError> {
        self.source
            .get_value(id)
            .ok_or(SelectError::MissingValue(id))
    }

    fn tmp(&self, id: ValueId) -> Result<Tmp, SelectError> {
        self.tmps
            .get(id.index() as usize)
            .copied()
            .flatten()
            .ok_or(SelectError::MissingValue(id))
    }

    fn child(&self, id: ValueId, index: usize) -> Result<ValueId, SelectError> {
        self.value(id)?
            .children()
            .get(index)
            .copied()
            .ok_or(SelectError::MissingChild(id))
    }

    fn width(ty: Type) -> Result<u32, SelectError> {
        match ty {
            Type::Int32 | Type::Float => Ok(4),
            Type::Int64 | Type::Double => Ok(8),
            Type::Void | Type::Tuple(_) => Err(SelectError::UnsupportedType(ty)),
        }
    }

    fn bank(ty: Type) -> Result<Bank, SelectError> {
        match ty {
            Type::Int32 | Type::Int64 => Ok(Bank::Gp),
            Type::Float | Type::Double => Ok(Bank::Fp),
            Type::Void | Type::Tuple(_) => Err(SelectError::UnsupportedType(ty)),
        }
    }

    fn destination(&mut self, ty: Type) -> Result<Tmp, SelectError> {
        match Self::bank(ty)? {
            Bank::Gp => Ok(self.fresh_gp()),
            Bank::Fp => Ok(self.fresh_fp()),
        }
    }

    fn select(&mut self, id: ValueId) -> Result<(), SelectError> {
        if self.returned {
            return Err(SelectError::ReturnNotLast);
        }
        let (ty, opcode) = {
            let value = self.value(id)?;
            (value.ty(), value.opcode())
        };
        let dst = match opcode {
            Opcode::Return => {
                self.select_return(id)?;
                self.returned = true;
                return Ok(());
            }
            Opcode::Nop => {
                self.ops.push(Op::Pad);
                return Ok(());
            }
            Opcode::Identity => {
                let child = self.child(id, 0)?;
                self.tmps[id.index() as usize] = Some(self.tmp(child)?);
                return Ok(());
            }
            Opcode::Const32
            | Opcode::Const64
            | Opcode::ConstFloat
            | Opcode::ConstDouble
            | Opcode::ArgumentReg => {
                self.select_leaf(id, ty, opcode)?;
                return Ok(());
            }
            _ => self.destination(ty)?,
        };
        match opcode {
            Opcode::Add
            | Opcode::Sub
            | Opcode::Mul
            | Opcode::Div
            | Opcode::UDiv
            | Opcode::BitAnd
            | Opcode::BitOr
            | Opcode::BitXor => {
                let left = self.tmp(self.child(id, 0)?)?;
                let right = self.tmp(self.child(id, 1)?)?;
                if ty.is_float() {
                    let op = match (ty, opcode) {
                        (Type::Float, Opcode::Add) => Op::FAdd32 { dst, left, right },
                        (Type::Float, Opcode::Sub) => Op::FSub32 { dst, left, right },
                        (Type::Float, Opcode::Mul) => Op::FMul32 { dst, left, right },
                        (Type::Float, Opcode::Div) => Op::FDiv32 { dst, left, right },
                        (Type::Double, Opcode::Add) => Op::FAdd { dst, left, right },
                        (Type::Double, Opcode::Sub) => Op::FSub { dst, left, right },
                        (Type::Double, Opcode::Mul) => Op::FMul { dst, left, right },
                        (Type::Double, Opcode::Div) => Op::FDiv { dst, left, right },
                        _ => return Err(SelectError::UnsupportedOpcode(opcode)),
                    };
                    self.ops.push(op);
                    self.tmps[id.index() as usize] = Some(dst);
                    return Ok(());
                }
                let width = Self::width(ty)?;
                let op = match opcode {
                    Opcode::Add => Op::Add {
                        dst,
                        left,
                        right,
                        width,
                    },
                    Opcode::Sub => Op::Sub {
                        dst,
                        left,
                        right,
                        width,
                    },
                    Opcode::Mul => Op::Mul {
                        dst,
                        left,
                        right,
                        width,
                    },
                    Opcode::Div => Op::SDiv {
                        dst,
                        left,
                        right,
                        width,
                    },
                    Opcode::UDiv => Op::UDiv {
                        dst,
                        left,
                        right,
                        width,
                    },
                    Opcode::BitAnd => Op::And {
                        dst,
                        left,
                        right,
                        width,
                    },
                    Opcode::BitOr => Op::Orr {
                        dst,
                        left,
                        right,
                        width,
                    },
                    Opcode::BitXor => Op::Eor {
                        dst,
                        left,
                        right,
                        width,
                    },
                    _ => unreachable!(),
                };
                self.ops.push(op);
            }
            Opcode::Shl | Opcode::SShr | Opcode::ZShr => {
                let source = self.tmp(self.child(id, 0)?)?;
                let count = self.child(id, 1)?;
                let count_value = self.value(count)?;
                let shift = match count_value.payload() {
                    Payload::Const32(value) => u64::from(value as u32),
                    Payload::Const64(value) => value as u64,
                    _ => return Err(SelectError::ShiftNotConstant(count)),
                };
                let width = Self::width(ty)?;
                let mask = u64::from(width * 8 - 1);
                let shift = (shift & mask) as u32;
                let op = match opcode {
                    Opcode::Shl => Op::Lsl {
                        dst,
                        source,
                        shift,
                        width,
                    },
                    Opcode::SShr => Op::Asr {
                        dst,
                        source,
                        shift,
                        width,
                    },
                    Opcode::ZShr => Op::Lsr {
                        dst,
                        source,
                        shift,
                        width,
                    },
                    _ => unreachable!(),
                };
                self.ops.push(op);
            }
            Opcode::Neg => {
                let source = self.tmp(self.child(id, 0)?)?;
                if ty == Type::Double {
                    self.ops.push(Op::FNeg { dst, source });
                } else if ty == Type::Float {
                    self.ops.push(Op::FNeg32 { dst, source });
                } else {
                    self.ops.push(Op::Neg {
                        dst,
                        source,
                        width: Self::width(ty)?,
                    });
                }
            }
            Opcode::Abs | Opcode::Sqrt => {
                let source = self.tmp(self.child(id, 0)?)?;
                match (ty, opcode) {
                    (Type::Double, Opcode::Abs) => self.ops.push(Op::FAbs { dst, source }),
                    (Type::Double, Opcode::Sqrt) => self.ops.push(Op::FSqrt { dst, source }),
                    (Type::Float, Opcode::Abs) => self.ops.push(Op::FAbs32 { dst, source }),
                    (Type::Float, Opcode::Sqrt) => self.ops.push(Op::FSqrt32 { dst, source }),
                    _ => return Err(SelectError::UnsupportedType(ty)),
                }
            }
            Opcode::IToD | Opcode::IToF => {
                let source = self.tmp(self.child(id, 0)?)?;
                let source_ty = self.value(self.child(id, 0)?)?.ty();
                if ty == Type::Float {
                    self.ops.push(Op::Scvtf32 {
                        dst,
                        source,
                        width: Self::width(source_ty)?,
                    });
                } else {
                    self.ops.push(Op::Scvtf {
                        dst,
                        source,
                        width: Self::width(source_ty)?,
                    });
                }
            }
            Opcode::Trunc => {
                let source = self.tmp(self.child(id, 0)?)?;
                self.ops.push(Op::Move {
                    dst,
                    source,
                    width: 4,
                });
            }
            Opcode::ZExt32 => {
                let source = self.tmp(self.child(id, 0)?)?;
                self.ops.push(Op::Uxtw { dst, source });
            }
            Opcode::SExt32 => {
                let source = self.tmp(self.child(id, 0)?)?;
                self.ops.push(Op::Sxtw { dst, source });
            }
            Opcode::Select => {
                let condition = self.tmp(self.child(id, 0)?)?;
                let when_true = self.tmp(self.child(id, 1)?)?;
                let when_false = self.tmp(self.child(id, 2)?)?;
                self.ops.push(Op::CmpImm {
                    left: condition,
                    value: 0,
                    width: 4,
                });
                let condition = super::encoding::Condition::Ne;
                match ty {
                    Type::Float => self.ops.push(Op::FCsel32 {
                        dst,
                        left: when_true,
                        right: when_false,
                        condition,
                    }),
                    Type::Double => self.ops.push(Op::FCsel {
                        dst,
                        left: when_true,
                        right: when_false,
                        condition,
                    }),
                    _ => self.ops.push(Op::Csel {
                        dst,
                        left: when_true,
                        right: when_false,
                        condition,
                        width: Self::width(ty)?,
                    }),
                }
            }
            Opcode::Equal
            | Opcode::NotEqual
            | Opcode::LessThan
            | Opcode::GreaterThan
            | Opcode::LessEqual
            | Opcode::GreaterEqual
            | Opcode::Above
            | Opcode::Below
            | Opcode::AboveEqual
            | Opcode::BelowEqual
            | Opcode::EqualOrUnordered => {
                let left = self.tmp(self.child(id, 0)?)?;
                let right = self.tmp(self.child(id, 1)?)?;
                let left_ty = self.value(self.child(id, 0)?)?.ty();
                if left_ty.is_float() {
                    if matches!(
                        opcode,
                        Opcode::Above | Opcode::Below | Opcode::AboveEqual | Opcode::BelowEqual
                    ) {
                        return Err(SelectError::UnsupportedOpcode(opcode));
                    }
                    if left_ty == Type::Float {
                        self.ops.push(Op::FCmp32 { left, right });
                    } else {
                        self.ops.push(Op::FCmp { left, right });
                    }
                    let one = self.fresh_gp();
                    let zero = self.fresh_gp();
                    self.ops.push(Op::MoveImm {
                        dst: one,
                        value: 1,
                        width: 4,
                    });
                    self.ops.push(Op::MoveImm {
                        dst: zero,
                        value: 0,
                        width: 4,
                    });
                    match opcode {
                        Opcode::EqualOrUnordered => {
                            self.ops.push(Op::Csel {
                                dst,
                                left: one,
                                right: zero,
                                condition: super::encoding::Condition::Eq,
                                width: 4,
                            });
                            self.ops.push(Op::Csel {
                                dst,
                                left: one,
                                right: dst,
                                condition: super::encoding::Condition::Vs,
                                width: 4,
                            });
                        }
                        Opcode::NotEqual => {
                            self.ops.push(Op::Csel {
                                dst,
                                left: one,
                                right: zero,
                                condition: super::encoding::Condition::Ne,
                                width: 4,
                            });
                            self.ops.push(Op::Csel {
                                dst,
                                left: zero,
                                right: dst,
                                condition: super::encoding::Condition::Vs,
                                width: 4,
                            });
                        }
                        _ => {
                            let condition = match opcode {
                                Opcode::Equal => super::encoding::Condition::Eq,
                                Opcode::LessThan => super::encoding::Condition::Mi,
                                Opcode::GreaterThan => super::encoding::Condition::Gt,
                                Opcode::LessEqual => super::encoding::Condition::Ls,
                                Opcode::GreaterEqual => super::encoding::Condition::Ge,
                                _ => return Err(SelectError::UnsupportedOpcode(opcode)),
                            };
                            self.ops.push(Op::Csel {
                                dst,
                                left: one,
                                right: zero,
                                condition,
                                width: 4,
                            });
                        }
                    }
                    self.tmps[id.index() as usize] = Some(dst);
                    return Ok(());
                }
                let condition = match opcode {
                    Opcode::Equal => super::encoding::Condition::Eq,
                    Opcode::NotEqual => super::encoding::Condition::Ne,
                    Opcode::LessThan => super::encoding::Condition::Lt,
                    Opcode::GreaterThan => super::encoding::Condition::Gt,
                    Opcode::LessEqual => super::encoding::Condition::Le,
                    Opcode::GreaterEqual => super::encoding::Condition::Ge,
                    Opcode::Above => super::encoding::Condition::Hi,
                    Opcode::Below => super::encoding::Condition::Ls,
                    Opcode::AboveEqual => super::encoding::Condition::Cs,
                    Opcode::BelowEqual => super::encoding::Condition::Cc,
                    _ => unreachable!(),
                };
                self.ops.push(Op::Cmp {
                    left,
                    right,
                    width: Self::width(left_ty)?,
                });
                let one = self.fresh_gp();
                let zero = self.fresh_gp();
                self.ops.push(Op::MoveImm {
                    dst: one,
                    value: 1,
                    width: 4,
                });
                self.ops.push(Op::MoveImm {
                    dst: zero,
                    value: 0,
                    width: 4,
                });
                self.ops.push(Op::Csel {
                    dst,
                    left: one,
                    right: zero,
                    condition,
                    width: 4,
                });
            }
            _ => return Err(SelectError::UnsupportedOpcode(opcode)),
        }
        self.tmps[id.index() as usize] = Some(dst);
        Ok(())
    }

    fn select_leaf(&mut self, id: ValueId, ty: Type, opcode: Opcode) -> Result<Tmp, SelectError> {
        let value = self.value(id)?;
        let dst = match opcode {
            Opcode::Const32 => {
                let Payload::Const32(raw) = value.payload() else {
                    return Err(SelectError::UnsupportedOpcode(opcode));
                };
                let dst = self.fresh_gp();
                self.ops.push(Op::MoveImm {
                    dst,
                    value: i64::from(raw),
                    width: 4,
                });
                dst
            }
            Opcode::Const64 => {
                let Payload::Const64(raw) = value.payload() else {
                    return Err(SelectError::UnsupportedOpcode(opcode));
                };
                let dst = self.fresh_gp();
                self.ops.push(Op::MoveImm {
                    dst,
                    value: raw,
                    width: 8,
                });
                dst
            }
            Opcode::ConstFloat => {
                let Payload::ConstFloat(raw) = value.payload() else {
                    return Err(SelectError::UnsupportedOpcode(opcode));
                };
                let bits = self.fresh_gp();
                let dst = self.fresh_fp();
                self.ops.push(Op::MoveImm {
                    dst: bits,
                    value: i64::from(raw.to_bits()),
                    width: 4,
                });
                self.ops.push(Op::FMoveFromGpr32 { dst, source: bits });
                dst
            }
            Opcode::ConstDouble => {
                let Payload::ConstDouble(raw) = value.payload() else {
                    return Err(SelectError::UnsupportedOpcode(opcode));
                };
                let bits = self.fresh_gp();
                let dst = self.fresh_fp();
                self.ops.push(Op::MoveImm {
                    dst: bits,
                    value: raw.to_bits() as i64,
                    width: 8,
                });
                self.ops.push(Op::FMoveFromGpr { dst, source: bits });
                dst
            }
            Opcode::ArgumentReg => {
                let Payload::ArgumentReg(register) = value.payload() else {
                    return Err(SelectError::UnsupportedOpcode(opcode));
                };
                let index = u32::from(register.index());
                if !is_allocatable_gpr(index) {
                    return Err(SelectError::UnsupportedType(ty));
                }
                if let Some(&tmp) = self.arguments.get(&index) {
                    tmp
                } else {
                    let tmp = Tmp::gp(index);
                    self.arguments.insert(index, tmp);
                    self.precolored.insert(tmp, index);
                    tmp
                }
            }
            _ => return Err(SelectError::UnsupportedOpcode(opcode)),
        };
        self.tmps[id.index() as usize] = Some(dst);
        Ok(dst)
    }

    fn select_return(&mut self, id: ValueId) -> Result<(), SelectError> {
        let value = self.value(id)?;
        let Some(child) = value.children().first().copied() else {
            self.ops.push(Op::Ret);
            return Ok(());
        };
        let ty = self.value(child)?.ty();
        let source = self.tmp(child)?;
        let width = Self::width(ty)?;
        match Self::bank(ty)? {
            Bank::Gp => {
                let dst = self.fresh_gp();
                self.ops.push(Op::Move { dst, source, width });
                self.precolored.insert(dst, 0);
            }
            Bank::Fp => {
                let dst = self.fresh_fp();
                if ty == Type::Float {
                    self.ops.push(Op::FMove32 { dst, source });
                } else {
                    self.ops.push(Op::FMove { dst, source });
                }
                self.precolored.insert(dst, 0);
            }
        }
        self.ops.push(Op::Ret);
        Ok(())
    }
}

/// Select a single-block B3 procedure.
pub fn select_b3(source: &B3Procedure) -> Result<Selected, SelectError> {
    let blocks: Vec<_> = source.blocks().collect();
    if blocks.len() != 1 {
        return Err(SelectError::MultipleBlocks(blocks.len()));
    }
    let mut builder = Builder::new(source);
    for &id in source.block_values(blocks[0]) {
        builder.select(id)?;
    }
    if !builder.returned {
        return Err(SelectError::MissingReturn);
    }
    Ok(Selected {
        procedure: Procedure::new([AirBlock::new(builder.ops, [])]),
        precolored: builder.precolored,
    })
}
