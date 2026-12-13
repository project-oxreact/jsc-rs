// SPDX-License-Identifier: BSD-3-Clause
//! Bridge from an allocated Air procedure to the GPR encoder. Registers come
//! from the allocator's coloring and spills from the resolved frame, so the
//! caller never guesses a physical register or a frame displacement. The
//! instruction list is already selected; B3 selection and lowering are out of
//! scope here.
//!
//! A move between a register and a spill is a reload or a store. Arithmetic
//! and compares need a register destination or left operand, matching x86-64.
//! An immediate destination, a memory-to-memory move, a memory arithmetic
//! operand, an FP temporary, and a temporary with neither a color nor a slot
//! are explicit errors instead of a silent fallback.

use super::{
    CallTarget, CmpsdPredicate, Condition, DivideKind, FpOperand, FramePlan, GprError, GprInst,
    GprOperand, GprWidth, Label, LaneOp, LaneWidth, ShiftCount, ShiftKind, SlowExit, VecArithOp,
    VecCompareKind, VecLogicalOp, VecOperand, VecShiftCount, VecShiftKind, Xmm, frame_enter,
    frame_leave, gpr_from_index, xmm_from_index,
};
use crate::air::{Allocation, Bank, Tmp};
use crate::baseline::x86_64::Gpr;

/// One allocated operand. A stack place is a frame-pointer displacement and
/// the byte size of the slot that contains it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Reg(Gpr),
    Xmm(Xmm),
    Stack { disp: i32, byte_size: u32 },
    Imm(i64),
}

/// One already-selected Air GPR instruction over allocated operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocatedInst {
    Label(Label),
    Move {
        width: GprWidth,
        dst: Place,
        src: Place,
    },
    Add {
        width: GprWidth,
        dst: Place,
        src: Place,
    },
    Sub {
        width: GprWidth,
        dst: Place,
        src: Place,
    },
    Mul {
        width: GprWidth,
        dst: Place,
        src: Place,
    },
    And {
        width: GprWidth,
        dst: Place,
        src: Place,
    },
    Or {
        width: GprWidth,
        dst: Place,
        src: Place,
    },
    Xor {
        width: GprWidth,
        dst: Place,
        src: Place,
    },
    Neg {
        width: GprWidth,
        dst: Place,
    },
    Not {
        width: GprWidth,
        dst: Place,
    },
    Shift {
        width: GprWidth,
        kind: ShiftKind,
        count: ShiftCount,
        dst: Place,
    },
    Divide {
        width: GprWidth,
        kind: DivideKind,
        divisor: Place,
        scratch: Option<Place>,
        slow: Label,
    },
    Cmp {
        width: GprWidth,
        left: Place,
        right: Place,
    },
    Test {
        width: GprWidth,
        left: Place,
        right: Place,
    },
    Branch {
        condition: Condition,
        target: Label,
    },
    Jump {
        target: Label,
    },
    /// A scalar double move. A stack source is a reload and a stack
    /// destination is a store.
    FpMove {
        dst: Place,
        src: Place,
    },
    FpAdd {
        dst: Place,
        src: Place,
    },
    FpSub {
        dst: Place,
        src: Place,
    },
    FpMul {
        dst: Place,
        src: Place,
    },
    FpDiv {
        dst: Place,
        src: Place,
    },
    FpCompare {
        left: Place,
        right: Place,
    },
    /// A 128-bit move. A stack source is a reload and a stack destination is
    /// a store.
    VecMove {
        dst: Place,
        src: Place,
        aligned: bool,
    },
    VecLogical {
        op: VecLogicalOp,
        dst: Place,
        src: Place,
    },
    VecArith {
        op: VecArithOp,
        dst: Place,
        src: Place,
    },
    VecLaneArith {
        op: LaneOp,
        width: LaneWidth,
        dst: Place,
        src: Place,
    },
    VecShift {
        width: LaneWidth,
        kind: VecShiftKind,
        count: VecShiftCount,
        dst: Place,
    },
    VecShuffle {
        selector: u8,
        dst: Place,
        src: Place,
    },
    VecCompare {
        width: LaneWidth,
        kind: VecCompareKind,
        dst: Place,
        src: Place,
    },
    Cmpsd {
        predicate: CmpsdPredicate,
        dst: Place,
        src: Place,
    },
    Call(CallTarget),
    /// Jump to a host slow path that is linked after emission.
    SlowExit(SlowExit),
    /// A function return. With a frame plan the leave is emitted first.
    Return,
}

/// Why an allocated procedure cannot be lowered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcedureError {
    /// The encoder rejected a concrete instruction.
    Gpr(GprError),
    /// The temporary is in the FP bank, which this lowering does not cover.
    Bank(Tmp),
    /// Neither a coloring nor a spill slot names the temporary.
    UnresolvedTmp(Tmp),
    /// The spill slot is smaller than the access width.
    SlotTooSmall { width: u32, byte_size: u32 },
    /// An immediate cannot be an instruction destination.
    ImmediateDestination,
    /// x86-64 has no memory-to-memory move in this subset.
    MemoryToMemory,
    /// Arithmetic or a compare needs its destination or left operand in a
    /// register.
    MemoryOperand,
    /// An immediate store needs a materialization this phase does not emit.
    ImmediateStore,
}

impl From<GprError> for ProcedureError {
    fn from(error: GprError) -> Self {
        Self::Gpr(error)
    }
}

impl std::fmt::Display for ProcedureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gpr(error) => write!(f, "{error}"),
            Self::Bank(tmp) => write!(f, "{tmp} is not a GPR temporary"),
            Self::UnresolvedTmp(tmp) => {
                write!(f, "{tmp} has neither a register nor a spill slot")
            }
            Self::SlotTooSmall { width, byte_size } => {
                write!(
                    f,
                    "{width}-byte access does not fit a {byte_size}-byte slot"
                )
            }
            Self::ImmediateDestination => write!(f, "an immediate is not a destination"),
            Self::MemoryToMemory => write!(f, "a memory-to-memory move is not encodable"),
            Self::MemoryOperand => {
                write!(f, "the destination or left operand must be a register")
            }
            Self::ImmediateStore => write!(f, "an immediate store is not emitted"),
        }
    }
}

impl std::error::Error for ProcedureError {}

const fn width_bytes(width: GprWidth) -> u32 {
    match width {
        GprWidth::W8 => 1,
        GprWidth::W16 => 2,
        GprWidth::W32 => 4,
        GprWidth::W64 => 8,
    }
}

/// Resolve one Air temporary from the allocator. A colored temporary becomes
/// a physical register; a spilled temporary becomes a frame-pointer place.
#[must_use = "the unresolved temporary is an error, not a fallback"]
pub fn resolve_tmp(tmp: Tmp, allocation: &Allocation) -> Result<Place, ProcedureError> {
    let bank = match tmp.bank {
        Bank::Gp => &allocation.gp,
        Bank::Fp => &allocation.fp,
    };
    if let Some(register) = bank.coloring.register(tmp) {
        return match tmp.bank {
            Bank::Gp => Ok(Place::Reg(gpr_from_index(register)?)),
            Bank::Fp => Ok(Place::Xmm(xmm_from_index(register)?)),
        };
    }
    if let Some(slot) = bank.frame.slot(tmp) {
        let disp = i32::try_from(slot.offset_from_fp)
            .map_err(|_| ProcedureError::Gpr(GprError::ImmediateOutOfRange))?;
        return Ok(Place::Stack {
            disp,
            byte_size: slot.byte_size,
        });
    }
    Err(ProcedureError::UnresolvedTmp(tmp))
}

fn xmm(place: Place) -> Result<Xmm, ProcedureError> {
    match place {
        Place::Xmm(register) => Ok(register),
        _ => Err(ProcedureError::MemoryOperand),
    }
}

fn register(place: Place) -> Result<Gpr, ProcedureError> {
    match place {
        Place::Reg(register) => Ok(register),
        _ => Err(ProcedureError::MemoryOperand),
    }
}

fn operand(place: Place) -> Result<GprOperand, ProcedureError> {
    match place {
        Place::Reg(register) => Ok(GprOperand::Reg(register)),
        Place::Imm(imm) => Ok(GprOperand::Imm(imm)),
        Place::Stack { .. } | Place::Xmm(_) => Err(ProcedureError::MemoryOperand),
    }
}

fn check_slot(width: GprWidth, byte_size: u32) -> Result<(), ProcedureError> {
    let width = width_bytes(width);
    if byte_size < width {
        return Err(ProcedureError::SlotTooSmall { width, byte_size });
    }
    Ok(())
}

fn move_inst(width: GprWidth, dst: Place, src: Place) -> Result<GprInst, ProcedureError> {
    if matches!(width, GprWidth::W8 | GprWidth::W16)
        && matches!(
            (dst, src),
            (Place::Reg(_), Place::Reg(_)) | (Place::Reg(_), Place::Imm(_))
        )
    {
        return Err(ProcedureError::Gpr(GprError::Unsupported(
            "8- and 16-bit register moves",
        )));
    }
    Ok(match (dst, src) {
        (Place::Reg(dst), Place::Reg(src)) => GprInst::Move {
            width,
            dst,
            src: GprOperand::Reg(src),
        },
        (Place::Reg(dst), Place::Imm(src)) => GprInst::Move {
            width,
            dst,
            src: GprOperand::Imm(src),
        },
        (Place::Reg(dst), Place::Stack { disp, byte_size }) => {
            check_slot(width, byte_size)?;
            GprInst::Load {
                width,
                dst,
                base: Gpr::Rbp,
                disp,
            }
        }
        (Place::Stack { disp, byte_size }, Place::Reg(src)) => {
            check_slot(width, byte_size)?;
            GprInst::Store {
                width,
                src,
                base: Gpr::Rbp,
                disp,
            }
        }
        (Place::Xmm(_), _) | (_, Place::Xmm(_)) => {
            return Err(ProcedureError::Gpr(GprError::Unsupported(
                "a floating-point operand in an integer move",
            )));
        }
        (Place::Stack { .. }, Place::Imm(_)) => return Err(ProcedureError::ImmediateStore),
        (Place::Stack { .. }, Place::Stack { .. }) => return Err(ProcedureError::MemoryToMemory),
        (Place::Imm(_), _) => return Err(ProcedureError::ImmediateDestination),
    })
}

fn lower_into(
    insts: &[AllocatedInst],
    framed: bool,
    out: &mut Vec<GprInst>,
) -> Result<(), ProcedureError> {
    for inst in insts {
        match *inst {
            AllocatedInst::Label(label) => out.push(GprInst::Label(label)),
            AllocatedInst::Move { width, dst, src } => {
                out.push(move_inst(width, dst, src)?);
            }
            AllocatedInst::Add { width, dst, src } => out.push(GprInst::Add {
                width,
                dst: register(dst)?,
                src: operand(src)?,
            }),
            AllocatedInst::Sub { width, dst, src } => out.push(GprInst::Sub {
                width,
                dst: register(dst)?,
                src: operand(src)?,
            }),
            AllocatedInst::Mul { width, dst, src } => out.push(GprInst::Mul {
                width,
                dst: register(dst)?,
                src: operand(src)?,
            }),
            AllocatedInst::And { width, dst, src } => out.push(GprInst::And {
                width,
                dst: register(dst)?,
                src: operand(src)?,
            }),
            AllocatedInst::Or { width, dst, src } => out.push(GprInst::Or {
                width,
                dst: register(dst)?,
                src: operand(src)?,
            }),
            AllocatedInst::Xor { width, dst, src } => out.push(GprInst::Xor {
                width,
                dst: register(dst)?,
                src: operand(src)?,
            }),
            AllocatedInst::Neg { width, dst } => out.push(GprInst::Neg {
                width,
                dst: register(dst)?,
            }),
            AllocatedInst::Not { width, dst } => out.push(GprInst::Not {
                width,
                dst: register(dst)?,
            }),
            AllocatedInst::Shift {
                width,
                kind,
                count,
                dst,
            } => out.push(GprInst::Shift {
                width,
                kind,
                count,
                dst: register(dst)?,
            }),
            AllocatedInst::Divide {
                width,
                kind,
                divisor,
                scratch,
                slow,
            } => out.push(GprInst::Divide {
                width,
                kind,
                divisor: register(divisor)?,
                scratch: scratch.map(register).transpose()?,
                slow,
            }),
            AllocatedInst::Cmp { width, left, right } => out.push(GprInst::Cmp {
                width,
                left: register(left)?,
                right: operand(right)?,
            }),
            AllocatedInst::Test { width, left, right } => out.push(GprInst::Test {
                width,
                left: register(left)?,
                right: register(right)?,
            }),
            AllocatedInst::Branch { condition, target } => {
                out.push(GprInst::Branch { condition, target });
            }
            AllocatedInst::Jump { target } => out.push(GprInst::Jump { target }),
            AllocatedInst::FpMove { dst, src } => match (dst, src) {
                (Place::Xmm(dst), Place::Xmm(src)) => out.push(GprInst::FpMove {
                    dst,
                    src: FpOperand::Reg(src),
                }),
                (Place::Xmm(dst), Place::Stack { disp, byte_size }) => {
                    check_slot(GprWidth::W64, byte_size)?;
                    out.push(GprInst::FpMove {
                        dst,
                        src: FpOperand::Memory {
                            base: Gpr::Rbp,
                            disp,
                        },
                    });
                }
                (Place::Stack { disp, byte_size }, Place::Xmm(src)) => {
                    check_slot(GprWidth::W64, byte_size)?;
                    out.push(GprInst::FpStore {
                        src,
                        base: Gpr::Rbp,
                        disp,
                    });
                }
                _ => {
                    return Err(ProcedureError::Gpr(GprError::Unsupported(
                        "this floating-point move form",
                    )));
                }
            },
            AllocatedInst::FpAdd { dst, src } => out.push(GprInst::FpAdd {
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::FpSub { dst, src } => out.push(GprInst::FpSub {
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::FpMul { dst, src } => out.push(GprInst::FpMul {
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::FpDiv { dst, src } => out.push(GprInst::FpDiv {
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::FpCompare { left, right } => {
                let right = match right {
                    Place::Xmm(register) => FpOperand::Reg(register),
                    Place::Stack { disp, byte_size } => {
                        check_slot(GprWidth::W64, byte_size)?;
                        FpOperand::Memory {
                            base: Gpr::Rbp,
                            disp,
                        }
                    }
                    _ => {
                        return Err(ProcedureError::Gpr(GprError::Unsupported(
                            "this floating-point compare form",
                        )));
                    }
                };
                out.push(GprInst::FpCompare {
                    left: xmm(left)?,
                    right,
                });
            }
            AllocatedInst::VecMove { dst, src, aligned } => match (dst, src) {
                (Place::Xmm(dst), Place::Xmm(src)) => out.push(GprInst::VecMove {
                    dst,
                    src: VecOperand::Reg(src),
                    aligned,
                }),
                (Place::Xmm(dst), Place::Stack { disp, byte_size }) => {
                    if byte_size < 16 {
                        return Err(ProcedureError::SlotTooSmall {
                            width: 16,
                            byte_size,
                        });
                    }
                    out.push(GprInst::VecMove {
                        dst,
                        src: VecOperand::Memory {
                            base: Gpr::Rbp,
                            disp,
                        },
                        aligned,
                    });
                }
                (Place::Stack { disp, byte_size }, Place::Xmm(src)) => {
                    if byte_size < 16 {
                        return Err(ProcedureError::SlotTooSmall {
                            width: 16,
                            byte_size,
                        });
                    }
                    out.push(GprInst::VecStore {
                        src,
                        base: Gpr::Rbp,
                        disp,
                        aligned,
                    });
                }
                _ => {
                    return Err(ProcedureError::Gpr(GprError::Unsupported(
                        "this vector move form",
                    )));
                }
            },
            AllocatedInst::VecLogical { op, dst, src } => out.push(GprInst::VecLogical {
                op,
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::VecArith { op, dst, src } => out.push(GprInst::VecArith {
                op,
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::VecLaneArith {
                op,
                width,
                dst,
                src,
            } => out.push(GprInst::VecLaneArith {
                op,
                width,
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::VecShift {
                width,
                kind,
                count,
                dst,
            } => {
                out.push(GprInst::VecShift {
                    width,
                    kind,
                    count,
                    dst: xmm(dst)?,
                });
            }
            AllocatedInst::VecShuffle { selector, dst, src } => out.push(GprInst::VecShuffle {
                selector,
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::VecCompare {
                width,
                kind,
                dst,
                src,
            } => out.push(GprInst::VecCompare {
                width,
                kind,
                dst: xmm(dst)?,
                src: xmm(src)?,
            }),
            AllocatedInst::Cmpsd {
                predicate,
                dst,
                src,
            } => {
                let src = match src {
                    Place::Xmm(register) => FpOperand::Reg(register),
                    Place::Stack { disp, byte_size } => {
                        check_slot(GprWidth::W64, byte_size)?;
                        FpOperand::Memory {
                            base: Gpr::Rbp,
                            disp,
                        }
                    }
                    _ => {
                        return Err(ProcedureError::Gpr(GprError::Unsupported(
                            "this scalar compare source",
                        )));
                    }
                };
                out.push(GprInst::Cmpsd {
                    predicate,
                    dst: xmm(dst)?,
                    src,
                });
            }
            AllocatedInst::Call(target) => out.push(GprInst::Call(target)),
            AllocatedInst::SlowExit(reason) => out.push(GprInst::SlowExit(reason)),
            AllocatedInst::Return => {
                if framed {
                    out.push(frame_leave());
                }
                out.push(GprInst::Ret);
            }
        }
    }
    Ok(())
}

/// Lower an allocated procedure. The frame, when present, adds a prologue and
/// a leave before every return. Spills and reloads are ordinary moves through
/// the resolved frame.
#[must_use = "lowering errors are returned, not logged"]
pub fn lower_procedure(
    insts: &[AllocatedInst],
    frame: Option<&FramePlan>,
) -> Result<Vec<GprInst>, ProcedureError> {
    let mut out = Vec::with_capacity(insts.len() + 2);
    if let Some(plan) = frame {
        out.push(frame_enter(plan.frame_size)?);
    }
    lower_into(insts, frame.is_some(), &mut out)?;
    Ok(out)
}
