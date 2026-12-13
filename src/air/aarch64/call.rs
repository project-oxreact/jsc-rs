// SPDX-License-Identifier: BSD-3-Clause
//! Bounded AAPCS64 call sequences.
//!
//! A call names its callee register, its arguments and its result. Integer
//! arguments go to `x0`..`x7` and floating-point arguments to `d0`..`d7`;
//! the result is read from `x0` or `d0` after the call. No stack argument,
//! indirect result or variadic case is placed. The sources are already
//! allocated temporaries, so this layer only orders the moves and the call.
//!
//! The caller-saved registers in [`super::registers`] are clobbered by the
//! call. A procedure that keeps a live value across one of these sequences
//! must allocate that value to a callee-saved register or to a spill slot;
//! the allocator's clobber model is outside this bounded layer.

use super::encoding::{
    Assembler, EncodeError, blr, fmov_double, mov_imm, mov_reg, str_double, str_gpr,
};
use super::registers::{
    DEFAULT_FP_PALETTE, DEFAULT_GP_PALETTE, is_allocatable_fp, is_allocatable_gpr,
};
use crate::air::{Bank, Tmp};

/// Largest number of register arguments this layer places.
pub const MAX_CALL_ARGS: usize = 16;

/// Where an argument goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgPlace {
    /// An integer register, `x0`..`x7`.
    Gp(u32),
    /// A floating-point register, `d0`..`d7`.
    Fp(u32),
    /// An outgoing stack slot, as a byte displacement from `sp`.
    Stack(u32),
}

/// Where an argument value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallValue {
    Gp(Tmp),
    Fp(Tmp),
    Imm(i64),
}

/// One argument and its destination register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallArg {
    pub value: CallValue,
    pub place: ArgPlace,
}

impl CallArg {
    #[must_use]
    pub const fn gp(value: Tmp, place: u32) -> Self {
        Self {
            value: CallValue::Gp(value),
            place: ArgPlace::Gp(place),
        }
    }

    #[must_use]
    pub const fn fp(value: Tmp, place: u32) -> Self {
        Self {
            value: CallValue::Fp(value),
            place: ArgPlace::Fp(place),
        }
    }

    #[must_use]
    pub const fn imm(value: i64, place: u32) -> Self {
        Self {
            value: CallValue::Imm(value),
            place: ArgPlace::Gp(place),
        }
    }

    /// A stack slot. The value must be an allocated temporary.
    #[must_use]
    pub const fn stack(value: Tmp, offset: u32) -> Self {
        let value = match value.bank {
            Bank::Gp => CallValue::Gp(value),
            Bank::Fp => CallValue::Fp(value),
        };
        Self {
            value,
            place: ArgPlace::Stack(offset),
        }
    }
}

/// Where the result is read and where it is copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallResult {
    None,
    Gp {
        dst: Tmp,
        from: u32,
    },
    Fp {
        dst: Tmp,
        from: u32,
    },
    /// An integer and a floating-point result, as two-register returns.
    Both {
        gp_dst: Tmp,
        gp_from: u32,
        fp_dst: Tmp,
        fp_from: u32,
    },
}

/// One indirect AAPCS64 call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallPlan {
    pub callee: Tmp,
    pub args: Vec<CallArg>,
    pub result: CallResult,
}

impl CallPlan {
    pub fn new(callee: Tmp) -> Self {
        Self {
            callee,
            args: Vec::new(),
            result: CallResult::None,
        }
    }
}

/// Why a call sequence was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError {
    TooManyArgs(usize),
    /// The callee is not a general register usable by `blr`.
    Callee(u32),
    /// A place is outside its argument register range.
    Place(ArgPlace),
    /// Two arguments use the same place.
    DuplicatePlace(ArgPlace),
    /// A value does not match the bank of its place.
    Bank {
        place: ArgPlace,
        tmp: Tmp,
    },
    /// An immediate can only be placed in an integer register.
    ImmediatePlace(ArgPlace),
    /// A stack displacement is not an aligned 8-byte slot in range.
    StackOffset(u32),
    /// The callee register is also an argument destination.
    CalleePlace(u32),
    /// A source or destination register is outside the file.
    Register {
        bank: Bank,
        register: u32,
    },
    /// A register source is also an argument destination, so the sequential
    /// moves could read a value another move already replaced.
    ClobberedSource {
        bank: Bank,
        register: u32,
    },
    Encode(EncodeError),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyArgs(count) => write!(f, "{count} arguments exceed the bound"),
            Self::Callee(register) => write!(f, "x{register} cannot be the callee"),
            Self::Place(place) => write!(f, "{place:?} is outside the argument range"),
            Self::DuplicatePlace(place) => write!(f, "{place:?} is used twice"),
            Self::Bank { place, tmp } => write!(f, "{tmp} does not match {place:?}"),
            Self::ImmediatePlace(place) => {
                write!(f, "an immediate cannot be placed in {place:?}")
            }
            Self::StackOffset(offset) => {
                write!(f, "stack argument offset {offset} is not a valid slot")
            }
            Self::CalleePlace(register) => {
                write!(
                    f,
                    "callee register {register} is also an argument destination"
                )
            }
            Self::Register { bank, register } => {
                write!(f, "register {register} is outside the {bank:?} file")
            }
            Self::ClobberedSource { bank, register } => {
                write!(
                    f,
                    "{bank:?} register {register} is both a source and a destination"
                )
            }
            Self::Encode(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for CallError {}

impl From<EncodeError> for CallError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

fn gp(register: u32) -> Result<u8, CallError> {
    u8::try_from(register)
        .ok()
        .filter(|register| is_allocatable_gpr(u32::from(*register)))
        .ok_or(CallError::Register {
            bank: Bank::Gp,
            register,
        })
}

fn fp(register: u32) -> Result<u8, CallError> {
    u8::try_from(register)
        .ok()
        .filter(|register| is_allocatable_fp(u32::from(*register)))
        .ok_or(CallError::Register {
            bank: Bank::Fp,
            register,
        })
}

fn place(place: ArgPlace) -> Result<(Bank, u8), CallError> {
    match place {
        ArgPlace::Gp(register) if register < 8 => Ok((Bank::Gp, gp(register)?)),
        ArgPlace::Fp(register) if register < 8 => Ok((Bank::Fp, fp(register)?)),
        _ => Err(CallError::Place(place)),
    }
}

const MAX_STACK_ARG_BYTES: u32 = 1024;

fn stack_offset(place: ArgPlace) -> Option<Result<u32, CallError>> {
    match place {
        ArgPlace::Stack(offset) => Some(
            if offset % 8 == 0
                && offset
                    .checked_add(8)
                    .is_some_and(|end| end <= MAX_STACK_ARG_BYTES)
            {
                Ok(offset)
            } else {
                Err(CallError::StackOffset(offset))
            },
        ),
        _ => None,
    }
}

/// Emit one call sequence.
///
/// A register source that is also another argument's destination is refused
/// instead of being reordered, so a caller that needs a cycle must break it
/// explicitly before building the plan.
pub fn lower_call(plan: &CallPlan) -> Result<Vec<u8>, CallError> {
    if plan.args.len() > MAX_CALL_ARGS {
        return Err(CallError::TooManyArgs(plan.args.len()));
    }
    if plan.callee.bank != Bank::Gp {
        return Err(CallError::Callee(plan.callee.index));
    }
    let callee = gp(plan.callee.index)?;
    let mut places = Vec::with_capacity(plan.args.len());
    let mut seen_gp = Vec::new();
    let mut seen_fp = Vec::new();
    let mut seen_stack = Vec::new();
    for arg in &plan.args {
        if let Some(offset) = stack_offset(arg.place) {
            let offset = offset?;
            if seen_stack.contains(&offset) {
                return Err(CallError::DuplicatePlace(arg.place));
            }
            seen_stack.push(offset);
            let bank = match arg.value {
                CallValue::Gp(tmp) => {
                    if tmp.bank != Bank::Gp {
                        return Err(CallError::Bank {
                            place: arg.place,
                            tmp,
                        });
                    }
                    Bank::Gp
                }
                CallValue::Fp(tmp) => {
                    if tmp.bank != Bank::Fp {
                        return Err(CallError::Bank {
                            place: arg.place,
                            tmp,
                        });
                    }
                    Bank::Fp
                }
                CallValue::Imm(_) => return Err(CallError::ImmediatePlace(arg.place)),
            };
            places.push(Place::Stack { offset, bank });
            continue;
        }
        let (bank, destination) = place(arg.place)?;
        match (bank, arg.place) {
            (Bank::Gp, ArgPlace::Gp(register)) => {
                if seen_gp.contains(&register) {
                    return Err(CallError::DuplicatePlace(arg.place));
                }
                seen_gp.push(register);
            }
            (Bank::Fp, ArgPlace::Fp(register)) => {
                if seen_fp.contains(&register) {
                    return Err(CallError::DuplicatePlace(arg.place));
                }
                seen_fp.push(register);
            }
            _ => return Err(CallError::Place(arg.place)),
        }
        places.push(Place::Register {
            bank,
            register: destination,
        });
    }

    for place in &places {
        if let Place::Register { register, .. } = *place
            && u32::from(register) == plan.callee.index
        {
            return Err(CallError::CalleePlace(plan.callee.index));
        }
    }

    for (index, arg) in plan.args.iter().enumerate() {
        let Place::Register {
            bank: own_bank,
            register: own_register,
        } = places[index]
        else {
            continue;
        };
        let (source_bank, source_register) = match arg.value {
            CallValue::Gp(tmp) => (Bank::Gp, tmp.index),
            CallValue::Fp(tmp) => (Bank::Fp, tmp.index),
            CallValue::Imm(_) => continue,
        };
        if own_bank == source_bank && u32::from(own_register) == source_register {
            continue;
        }
        for place in &places {
            if let Place::Register { bank, register } = *place
                && bank == source_bank
                && u32::from(register) == source_register
            {
                return Err(CallError::ClobberedSource {
                    bank: source_bank,
                    register: source_register,
                });
            }
        }
    }

    let mut asm = Assembler::new();
    for (arg, place) in plan.args.iter().zip(&places) {
        match (*place, arg.value) {
            (Place::Register { bank, register }, CallValue::Gp(tmp)) => {
                if bank != Bank::Gp || tmp.bank != Bank::Gp {
                    return Err(CallError::Bank {
                        place: arg.place,
                        tmp,
                    });
                }
                let source = gp(tmp.index)?;
                if source != register {
                    asm.emit(mov_reg(register, source, 8)?);
                }
            }
            (Place::Register { bank, register }, CallValue::Fp(tmp)) => {
                if bank != Bank::Fp || tmp.bank != Bank::Fp {
                    return Err(CallError::Bank {
                        place: arg.place,
                        tmp,
                    });
                }
                let source = fp(tmp.index)?;
                if source != register {
                    asm.emit(fmov_double(register, source)?);
                }
            }
            (Place::Register { bank, register }, CallValue::Imm(value)) => {
                if bank != Bank::Gp {
                    return Err(CallError::ImmediatePlace(arg.place));
                }
                for word in mov_imm(register, value, 8)? {
                    asm.emit(word);
                }
            }
            (Place::Stack { offset, bank }, CallValue::Gp(tmp)) => {
                if bank != Bank::Gp || tmp.bank != Bank::Gp {
                    return Err(CallError::Bank {
                        place: arg.place,
                        tmp,
                    });
                }
                asm.emit(str_gpr(gp(tmp.index)?, 31, i64::from(offset), 8)?);
            }
            (Place::Stack { offset, bank }, CallValue::Fp(tmp)) => {
                if bank != Bank::Fp || tmp.bank != Bank::Fp {
                    return Err(CallError::Bank {
                        place: arg.place,
                        tmp,
                    });
                }
                asm.emit(str_double(fp(tmp.index)?, 31, i64::from(offset))?);
            }
            (Place::Stack { .. }, CallValue::Imm(_)) => {
                return Err(CallError::ImmediatePlace(arg.place));
            }
        }
    }
    asm.emit(blr(callee)?);
    match plan.result {
        CallResult::None => {}
        CallResult::Gp { dst, from } => {
            if dst.bank != Bank::Gp {
                return Err(CallError::Bank {
                    place: ArgPlace::Gp(from),
                    tmp: dst,
                });
            }
            let source = gp(from)?;
            let destination = gp(dst.index)?;
            if source != destination {
                asm.emit(mov_reg(destination, source, 8)?);
            }
        }
        CallResult::Fp { dst, from } => {
            if dst.bank != Bank::Fp {
                return Err(CallError::Bank {
                    place: ArgPlace::Fp(from),
                    tmp: dst,
                });
            }
            let source = fp(from)?;
            let destination = fp(dst.index)?;
            if source != destination {
                asm.emit(fmov_double(destination, source)?);
            }
        }
        CallResult::Both {
            gp_dst,
            gp_from,
            fp_dst,
            fp_from,
        } => {
            if gp_dst.bank != Bank::Gp || fp_dst.bank != Bank::Fp {
                return Err(CallError::Bank {
                    place: ArgPlace::Gp(gp_from),
                    tmp: gp_dst,
                });
            }
            let gp_source = gp(gp_from)?;
            let gp_destination = gp(gp_dst.index)?;
            if gp_source != gp_destination {
                asm.emit(mov_reg(gp_destination, gp_source, 8)?);
            }
            let fp_source = fp(fp_from)?;
            let fp_destination = fp(fp_dst.index)?;
            if fp_source != fp_destination {
                asm.emit(fmov_double(fp_destination, fp_source)?);
            }
        }
    }
    Ok(asm.finish()?)
}

#[derive(Clone, Copy)]
enum Place {
    Register { bank: Bank, register: u8 },
    Stack { offset: u32, bank: Bank },
}

/// A fixed-size call description for an allocated Air operation.
///
/// The integrated Air op accepts up to sixteen arguments, mixing register
/// and stack places. The result is moved from `x0`/`d0` after the call; the
/// `from` fields in [`CallResult`] are kept for the standalone plan and are
/// ignored here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallOp {
    pub callee: Tmp,
    pub args: [Option<CallArg>; MAX_CALL_OP_ARGS],
    pub result: CallResult,
}

/// Arguments accepted by one integrated call operation.
pub const MAX_CALL_OP_ARGS: usize = 16;

impl CallOp {
    #[must_use]
    pub const fn new(callee: Tmp) -> Self {
        Self {
            callee,
            args: [None; MAX_CALL_OP_ARGS],
            result: CallResult::None,
        }
    }

    /// Fill the next free argument slot.
    pub fn push(&mut self, arg: CallArg) -> Result<(), CallError> {
        for slot in &mut self.args {
            if slot.is_none() {
                *slot = Some(arg);
                return Ok(());
            }
        }
        Err(CallError::TooManyArgs(MAX_CALL_OP_ARGS + 1))
    }

    /// The live-through clobbers of this call.
    ///
    /// Only registers the allocator may actually name are listed. The
    /// platform and intra-procedure scratch registers are reserved, so no
    /// allocated temporary can live there.
    #[must_use]
    pub fn late_clobbers(&self) -> Vec<Tmp> {
        let mut clobbers = Vec::new();
        clobbers.extend(DEFAULT_GP_PALETTE.iter().copied().map(Tmp::gp));
        clobbers.extend(DEFAULT_FP_PALETTE.iter().copied().map(Tmp::fp));
        clobbers
    }

    /// The 16-byte aligned outgoing stack area this call needs.
    #[must_use]
    pub fn stack_bytes(&self) -> u32 {
        let mut bytes = 0u32;
        for arg in self.args.iter().flatten() {
            if let ArgPlace::Stack(offset) = arg.place {
                bytes = bytes.max(offset.saturating_add(8));
            }
        }
        bytes.div_ceil(16) * 16
    }

    /// The standalone plan, with the same arguments and result.
    #[must_use]
    pub fn plan(&self) -> CallPlan {
        CallPlan {
            callee: self.callee,
            args: self.args.iter().flatten().copied().collect(),
            result: self.result,
        }
    }
}
