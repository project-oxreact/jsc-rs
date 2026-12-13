// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from the pinned `b3/air/AirCCallingConvention.cpp`,
// `b3/air/AirCCallSpecial.cpp`, and `jit/CCallHelpers.h` (System V argument
// registers, stack slots, and caller-saved sets).
// See `air/WEBKIT-LICENSES` for the original notices and terms.
//! Checked scalar call lowering and callback-record simulation.
//!
//! Argument sources are staged into caller-provided frame slots before the
//! destination moves, so a source register that is also a destination cannot
//! be overwritten. GP and FP sources use their own banks, and a stack
//! destination is reached through a caller-provided scratch register. Live
//! caller registers are spilled before the call and reloaded after it, giving
//! a deopt snapshot that can be compared exactly.
//!
//! Float, Double, and V128 arguments share the XMM argument registers and
//! spill to 8- or 16-byte stack slots as the register banks fill; composites of
//! up to two eightbytes return in the classified rax/rdx/xmm0/xmm1 registers.
//!
//! An external call is not executed. A [`CallbackRecord`] supplies the
//! arguments it expects, its results, its caller-saved clobbers, and bounded
//! child and nested-call records. The simulator runs the setup bytes through
//! the model, compares the observed ABI arguments, applies the record
//! (including nested calls up to [`MAX_CALL_DEPTH`]), runs the restore bytes,
//! and checks that every preserved caller register is exact. Exceptions,
//! cancellation, argument mismatches, and depth exhaustion restore the
//! preserved caller state before the error is returned.

use super::{
    FpOperand, Gpr, GprInst, GprOperand, GprWidth, Machine, ModelError, ModelFlags, VecOperand,
    Xmm, gpr_from_index, xmm_from_index,
};
use crate::air::{
    Bank, CCALL_CLOBBERS_FP, CCALL_CLOBBERS_GP, CCallError, CCallPlan, CPlace, CReturn, CValue,
    CallingConvention, FP_ARGUMENT_REGISTERS, GP_ARGUMENT_REGISTERS, MAX_C_ARGUMENTS, RETURN_FPR,
    RETURN_GPR, RETURN_GPR2, SCALAR_CALLER_SAVES_FP, SCALAR_CALLER_SAVES_GP, STACK_ALIGNMENT_BYTES,
    Tmp,
};
use std::collections::BTreeMap;

/// Deepest nested callback record the simulator applies.
pub const MAX_CALL_DEPTH: usize = 8;

/// Most callback records one simulation may apply.
pub const MAX_CALLBACK_RECORDS: usize = 64;

/// Where one argument value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallSource {
    Gp(Gpr),
    Xmm(Xmm),
    /// A frame-pointer memory operand.
    Stack {
        disp: i32,
    },
    Imm(i64),
}

/// One argument and its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallArgument {
    pub value: CValue,
    pub source: CallSource,
}

/// Why a call could not be planned or simulated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    Placement(CCallError),
    ArgumentCount,
    Unsupported(&'static str),
    /// A spill or staging slot is not a negative frame displacement.
    Slot(i32),
    /// Two required slots overlap.
    SlotOverlap(i32),
    /// A 16-byte vector slot or preserve slot is not 16-byte aligned.
    Alignment(i32),
    /// The outgoing stack pointer is not 16-byte aligned for a vector argument.
    StackAlignment(u64),
    /// The callback cancelled the enclosing call.
    Cancelled,
    /// The callback raised an exception with this payload.
    CallbackException(u64),
    /// The scratch GP register is a destination or a stack pointer.
    ScratchConflict(Gpr),
    ScratchFpConflict(Xmm),
    Model(ModelError),
    CallbackArgument {
        index: usize,
    },
    Depth,
    Records,
    Preserved {
        index: usize,
    },
}

impl From<CCallError> for CallError {
    fn from(error: CCallError) -> Self {
        Self::Placement(error)
    }
}

impl From<ModelError> for CallError {
    fn from(error: ModelError) -> Self {
        Self::Model(error)
    }
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Placement(error) => write!(f, "{error:?}"),
            Self::ArgumentCount => write!(f, "argument count does not match the plan"),
            Self::Unsupported(what) => write!(f, "{what} is not supported by call lowering"),
            Self::Slot(slot) => write!(f, "slot {slot} is not a negative frame displacement"),
            Self::SlotOverlap(slot) => write!(f, "slot {slot} is used twice"),
            Self::Alignment(slot) => {
                write!(f, "slot {slot} is not 16-byte aligned for a vector")
            }
            Self::StackAlignment(rsp) => {
                write!(f, "stack pointer {rsp:#x} is not 16-byte aligned")
            }
            Self::Cancelled => write!(f, "the callback cancelled the call"),
            Self::CallbackException(payload) => {
                write!(f, "the callback raised exception {payload:#x}")
            }
            Self::ScratchConflict(register) => {
                write!(
                    f,
                    "scratch {} conflicts with a call destination",
                    *register as u8
                )
            }
            Self::ScratchFpConflict(register) => {
                write!(
                    f,
                    "scratch xmm{} conflicts with a call destination",
                    register.code()
                )
            }
            Self::Model(error) => write!(f, "{error}"),
            Self::CallbackArgument { index } => {
                write!(f, "callback argument {index} does not match")
            }
            Self::Depth => write!(f, "the callback nesting limit was reached"),
            Self::Records => write!(f, "the callback record budget was reached"),
            Self::Preserved { index } => write!(f, "preserved register {index} was not restored"),
        }
    }
}

impl std::error::Error for CallError {}

/// Argument moves, the call, and the restore of preserved caller registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSequence {
    pub plan: CCallPlan,
    pub setup: Vec<GprInst>,
    pub call: GprInst,
    pub restore: Vec<GprInst>,
    pub preserved_gp: Vec<(Gpr, i32)>,
    pub preserved_fp: Vec<(Xmm, i32)>,
    /// The staged slot for each argument, or `None` when the source was not a
    /// register.
    pub staged: Vec<Option<i32>>,
}

impl CallSequence {
    /// Setup, call, and restore in emission order.
    #[must_use]
    pub fn instructions(&self) -> Vec<GprInst> {
        let mut out = Vec::with_capacity(self.setup.len() + 1 + self.restore.len());
        out.extend_from_slice(&self.setup);
        out.push(self.call);
        out.extend_from_slice(&self.restore);
        out
    }
}

fn round_up(value: u32, alignment: u32) -> Result<u32, CallError> {
    let excess = value % alignment;
    if excess == 0 {
        Ok(value)
    } else {
        value
            .checked_add(alignment - excess)
            .ok_or(CallError::Unsupported("a stack offset overflow"))
    }
}

fn check_slots(slots: &[(i32, &'static str)]) -> Result<(), CallError> {
    let mut ranges: Vec<(i64, i64)> = Vec::new();
    for (slot, _) in slots {
        if *slot > -8 {
            return Err(CallError::Slot(*slot));
        }
        let start = i64::from(*slot);
        let end = start + 8;
        if ranges
            .iter()
            .any(|(existing_start, existing_end)| start < *existing_end && *existing_start < end)
        {
            return Err(CallError::SlotOverlap(*slot));
        }
        ranges.push((start, end));
    }
    Ok(())
}

fn width_of(value: CValue) -> Result<u32, CallError> {
    match value {
        CValue::Int32 | CValue::Float => Ok(4),
        CValue::Int64 | CValue::Double => Ok(8),
        CValue::V128 => Ok(16),
        CValue::Void | CValue::Tuple => Err(CallError::Unsupported("this call argument")),
    }
}

fn value_bank(value: CValue) -> Result<Bank, CallError> {
    Ok(match value {
        CValue::Int32 | CValue::Int64 => Bank::Gp,
        CValue::Float | CValue::Double | CValue::V128 => Bank::Fp,
        CValue::Void | CValue::Tuple => {
            return Err(CallError::Unsupported("this call argument"));
        }
    })
}

fn source_register(value: CValue, source: CallSource) -> Result<bool, CallError> {
    match (value, source) {
        (CValue::Int32 | CValue::Int64, CallSource::Gp(_)) => Ok(true),
        (CValue::Int32 | CValue::Int64, CallSource::Imm(_) | CallSource::Stack { .. }) => Ok(false),
        (CValue::Float | CValue::Double | CValue::V128, CallSource::Xmm(_)) => Ok(true),
        (CValue::Float | CValue::Double | CValue::V128, CallSource::Stack { .. }) => Ok(false),
        _ => Err(CallError::Unsupported("the argument source bank")),
    }
}

fn gp_value_inst(
    width: u32,
    dst: Gpr,
    source: CallSource,
    staged: Option<i32>,
) -> Result<GprInst, CallError> {
    let gpr_width = match width {
        4 => GprWidth::W32,
        8 => GprWidth::W64,
        _ => return Err(CallError::Unsupported("this argument width")),
    };
    Ok(match (source, staged) {
        (_, Some(disp)) => GprInst::Load {
            width: gpr_width,
            dst,
            base: Gpr::Rbp,
            disp,
        },
        (CallSource::Gp(src), None) => GprInst::Move {
            width: gpr_width,
            dst,
            src: GprOperand::Reg(src),
        },
        (CallSource::Imm(imm), None) => GprInst::Move {
            width: gpr_width,
            dst,
            src: GprOperand::Imm(imm),
        },
        (CallSource::Stack { disp }, None) => GprInst::Load {
            width: gpr_width,
            dst,
            base: Gpr::Rbp,
            disp,
        },
        (CallSource::Xmm(_), None) => {
            return Err(CallError::Unsupported(
                "an XMM source for an integer argument",
            ));
        }
    })
}

fn fp_value_inst(dst: Xmm, source: CallSource, staged: Option<i32>) -> Result<GprInst, CallError> {
    Ok(match (source, staged) {
        (_, Some(disp)) => GprInst::FpMove {
            dst,
            src: FpOperand::Memory {
                base: Gpr::Rbp,
                disp,
            },
        },
        (CallSource::Xmm(src), None) => GprInst::FpMove {
            dst,
            src: FpOperand::Reg(src),
        },
        (CallSource::Stack { disp }, None) => GprInst::FpMove {
            dst,
            src: FpOperand::Memory {
                base: Gpr::Rbp,
                disp,
            },
        },
        _ => return Err(CallError::Unsupported("this floating argument source")),
    })
}

fn place_extended_call(
    convention: CallingConvention,
    args: &[CValue],
    result: CReturn,
) -> Result<CCallPlan, CallError> {
    if convention != CallingConvention::LinuxX64SysV {
        return Err(CallError::Placement(CCallError::Convention { convention }));
    }
    if args.len() > MAX_C_ARGUMENTS {
        return Err(CallError::Placement(CCallError::ArgLimit {
            count: args.len(),
        }));
    }
    let mut gp_count = 0usize;
    let mut fp_count = 0usize;
    let mut stack_offset = 0u32;
    let mut slot = 0u32;
    let mut placed = Vec::with_capacity(args.len());
    for value in args.iter().copied() {
        let width = width_of(value)?;
        let bank = value_bank(value)?;
        let register = match bank {
            Bank::Gp if gp_count < GP_ARGUMENT_REGISTERS.len() => {
                let register = GP_ARGUMENT_REGISTERS[gp_count];
                gp_count += 1;
                Some(Tmp::gp(register))
            }
            Bank::Fp if fp_count < FP_ARGUMENT_REGISTERS.len() => {
                let register = FP_ARGUMENT_REGISTERS[fp_count];
                fp_count += 1;
                Some(Tmp::fp(register))
            }
            _ => None,
        };
        if let Some(tmp) = register {
            placed.push(CPlace::Reg { tmp, width });
            continue;
        }
        let alignment = if value == CValue::V128 { 16 } else { 8 };
        stack_offset = round_up(stack_offset, alignment)?;
        if value == CValue::V128 && !stack_offset.is_multiple_of(16) {
            return Err(CallError::Alignment(stack_offset as i32));
        }
        if i32::try_from(stack_offset).is_err() {
            return Err(CallError::Unsupported("a stack offset"));
        }
        let size = if value == CValue::V128 { 16 } else { 8 };
        placed.push(CPlace::Stack {
            bank,
            offset: stack_offset,
            slot,
            width,
        });
        stack_offset = stack_offset
            .checked_add(size)
            .ok_or(CallError::Unsupported("a stack offset overflow"))?;
        slot = slot
            .checked_add(1)
            .ok_or(CallError::Unsupported("a stack slot overflow"))?;
    }
    let call_arg_area = round_up(stack_offset, STACK_ALIGNMENT_BYTES)?;
    Ok(CCallPlan {
        convention,
        args: placed,
        results: result_places(result)?,
        stack_bytes: stack_offset,
        call_arg_area,
        caller_saves_gp: SCALAR_CALLER_SAVES_GP.to_vec(),
        caller_saves_fp: SCALAR_CALLER_SAVES_FP.to_vec(),
        clobbers_gp: CCALL_CLOBBERS_GP.to_vec(),
        clobbers_fp: CCALL_CLOBBERS_FP.to_vec(),
    })
}

fn result_places(result: CReturn) -> Result<Vec<CPlace>, CallError> {
    match result {
        CReturn::Value(CValue::Void) => Ok(Vec::new()),
        CReturn::Value(CValue::Int32) => Ok(vec![CPlace::Reg {
            tmp: Tmp::gp(RETURN_GPR),
            width: 4,
        }]),
        CReturn::Value(CValue::Int64) => Ok(vec![CPlace::Reg {
            tmp: Tmp::gp(RETURN_GPR),
            width: 8,
        }]),
        CReturn::Value(CValue::Float) => Ok(vec![CPlace::Reg {
            tmp: Tmp::fp(RETURN_FPR),
            width: 4,
        }]),
        CReturn::Value(CValue::Double) => Ok(vec![CPlace::Reg {
            tmp: Tmp::fp(RETURN_FPR),
            width: 8,
        }]),
        CReturn::Value(CValue::V128) => Ok(vec![CPlace::Reg {
            tmp: Tmp::fp(RETURN_FPR),
            width: 16,
        }]),
        CReturn::Value(CValue::Tuple) => Err(CallError::Unsupported("a composite return")),
        CReturn::Pair(first, second) => {
            if matches!(first, CValue::V128 | CValue::Tuple | CValue::Void)
                || matches!(second, CValue::V128 | CValue::Tuple | CValue::Void)
            {
                return Err(CallError::Unsupported("this composite return"));
            }
            let mut gp_index = 0usize;
            let mut fp_index = 0usize;
            let mut places = Vec::with_capacity(2);
            for value in [first, second] {
                if value_bank(value)? == Bank::Gp {
                    let register = if gp_index == 0 {
                        RETURN_GPR
                    } else {
                        RETURN_GPR2
                    };
                    gp_index += 1;
                    places.push(CPlace::Reg {
                        tmp: Tmp::gp(register),
                        width: 8,
                    });
                } else {
                    let register = if fp_index == 0 { RETURN_FPR } else { 1 };
                    fp_index += 1;
                    places.push(CPlace::Reg {
                        tmp: Tmp::fp(register),
                        width: 8,
                    });
                }
            }
            Ok(places)
        }
    }
}

/// Plan argument moves, a call, and the restore of preserved caller registers.
///
/// `arg_slots` and the preserve slots are negative frame-pointer
/// displacements. Register sources are staged there before any destination
/// is written. A stack destination is written through `scratch_gp` or
/// `scratch_fp`; both scratch names are refused when they are also call
/// destinations.
#[must_use = "call planning errors are returned, not logged"]
#[allow(clippy::too_many_arguments)]
pub fn plan_call(
    convention: CallingConvention,
    callee: super::CallTarget,
    args: &[CallArgument],
    result: CReturn,
    arg_slots: &[i32],
    preserved_gp: &[(Gpr, i32)],
    preserved_fp: &[(Xmm, i32)],
    scratch_gp: Gpr,
    scratch_fp: Xmm,
) -> Result<CallSequence, CallError> {
    let values: Vec<CValue> = args.iter().map(|arg| arg.value).collect();
    let plan = place_extended_call(convention, &values, result)?;
    if plan.args.len() != args.len() || arg_slots.len() != args.len() {
        return Err(CallError::ArgumentCount);
    }
    let mut slot_checks: Vec<(i32, &'static str)> = Vec::new();
    for slot in arg_slots {
        slot_checks.push((*slot, "argument"));
    }
    for (_, slot) in preserved_gp {
        slot_checks.push((*slot, "gp preserve"));
    }
    for (_, slot) in preserved_fp {
        slot_checks.push((*slot, "fp preserve"));
    }
    check_slots(&slot_checks)?;

    if preserved_gp
        .iter()
        .any(|(register, _)| matches!(register, Gpr::Rsp | Gpr::Rbp))
    {
        return Err(CallError::Unsupported("preserving a stack pointer"));
    }
    let mut gp_destinations = Vec::new();
    let mut fp_destinations = Vec::new();
    for place in &plan.args {
        if let CPlace::Reg { tmp, .. } = place {
            match tmp.bank {
                Bank::Gp => gp_destinations.push(
                    gpr_from_index(tmp.index)
                        .map_err(|_| CallError::Unsupported("a GP call destination"))?,
                ),
                Bank::Fp => fp_destinations.push(
                    xmm_from_index(tmp.index)
                        .map_err(|_| CallError::Unsupported("an FP call destination"))?,
                ),
            }
        }
    }
    if gp_destinations.contains(&scratch_gp) || matches!(scratch_gp, Gpr::Rsp | Gpr::Rbp) {
        return Err(CallError::ScratchConflict(scratch_gp));
    }
    if fp_destinations.contains(&scratch_fp) {
        return Err(CallError::ScratchFpConflict(scratch_fp));
    }

    let mut setup = Vec::new();
    for (register, disp) in preserved_gp {
        setup.push(GprInst::Store {
            width: GprWidth::W64,
            src: *register,
            base: Gpr::Rbp,
            disp: *disp,
        });
    }
    for (register, disp) in preserved_fp {
        setup.push(GprInst::FpStore {
            src: *register,
            base: Gpr::Rbp,
            disp: *disp,
        });
    }

    let mut staged = vec![None; args.len()];
    for (index, (argument, place)) in args.iter().zip(&plan.args).enumerate() {
        let width = width_of(argument.value)?;
        if place.width() != width && !(argument.value == CValue::Double && place.width() == 8) {
            return Err(CallError::Unsupported("the placed argument width"));
        }
        if source_register(argument.value, argument.source)? {
            let disp = arg_slots[index];
            staged[index] = Some(disp);
            match argument.source {
                CallSource::Gp(register) => setup.push(GprInst::Store {
                    width: match width {
                        4 => GprWidth::W32,
                        8 => GprWidth::W64,
                        _ => return Err(CallError::Unsupported("this argument width")),
                    },
                    src: register,
                    base: Gpr::Rbp,
                    disp,
                }),
                CallSource::Xmm(register) => {
                    if argument.value == CValue::V128 {
                        if disp % 16 != 0 {
                            return Err(CallError::Alignment(disp));
                        }
                        setup.push(GprInst::VecStore {
                            src: register,
                            base: Gpr::Rbp,
                            disp,
                            aligned: false,
                        });
                    } else {
                        setup.push(GprInst::FpStore {
                            src: register,
                            base: Gpr::Rbp,
                            disp,
                        });
                    }
                }
                CallSource::Imm(_) | CallSource::Stack { .. } => {
                    unreachable!("source_register only stages registers")
                }
            }
        }
    }

    for (index, (argument, place)) in args.iter().zip(&plan.args).enumerate() {
        let width = width_of(argument.value)?;
        let staged_slot = staged[index];
        match *place {
            CPlace::Reg { tmp, .. } => match tmp.bank {
                Bank::Gp => {
                    let dst = gpr_from_index(tmp.index)
                        .map_err(|_| CallError::Unsupported("a GP call destination"))?;
                    setup.push(gp_value_inst(width, dst, argument.source, staged_slot)?);
                }
                Bank::Fp => {
                    let dst = xmm_from_index(tmp.index)
                        .map_err(|_| CallError::Unsupported("an FP call destination"))?;
                    if argument.value == CValue::V128 {
                        let src = match (argument.source, staged_slot) {
                            (_, Some(disp)) => VecOperand::Memory {
                                base: Gpr::Rbp,
                                disp,
                            },
                            (CallSource::Xmm(src), None) => VecOperand::Reg(src),
                            (CallSource::Stack { disp }, None) => VecOperand::Memory {
                                base: Gpr::Rbp,
                                disp,
                            },
                            _ => {
                                return Err(CallError::Unsupported("this vector argument source"));
                            }
                        };
                        setup.push(GprInst::VecMove {
                            dst,
                            src,
                            aligned: false,
                        });
                    } else {
                        setup.push(fp_value_inst(dst, argument.source, staged_slot)?);
                    }
                }
            },
            CPlace::Stack {
                bank,
                offset,
                width: slot_width,
                ..
            } => {
                let offset = i32::try_from(offset)
                    .map_err(|_| CallError::Unsupported("a stack argument offset"))?;
                match bank {
                    Bank::Gp => {
                        let slot = match staged_slot {
                            Some(disp)
                                if argument.value == CValue::Int32
                                    || argument.value == CValue::Int64 =>
                            {
                                GprInst::Load {
                                    width: match width {
                                        4 => GprWidth::W32,
                                        8 => GprWidth::W64,
                                        _ => {
                                            return Err(CallError::Unsupported(
                                                "this argument width",
                                            ));
                                        }
                                    },
                                    dst: scratch_gp,
                                    base: Gpr::Rbp,
                                    disp,
                                }
                            }
                            _ => match argument.source {
                                CallSource::Imm(imm) => GprInst::Move {
                                    width: match slot_width {
                                        4 => GprWidth::W32,
                                        8 => GprWidth::W64,
                                        _ => {
                                            return Err(CallError::Unsupported(
                                                "this stack argument width",
                                            ));
                                        }
                                    },
                                    dst: scratch_gp,
                                    src: GprOperand::Imm(imm),
                                },
                                CallSource::Stack { disp } => GprInst::Load {
                                    width: match slot_width {
                                        4 => GprWidth::W32,
                                        8 => GprWidth::W64,
                                        _ => {
                                            return Err(CallError::Unsupported(
                                                "this stack argument width",
                                            ));
                                        }
                                    },
                                    dst: scratch_gp,
                                    base: Gpr::Rbp,
                                    disp,
                                },
                                _ => {
                                    return Err(CallError::Unsupported(
                                        "this stack argument source",
                                    ));
                                }
                            },
                        };
                        setup.push(slot);
                        setup.push(GprInst::Store {
                            width: match slot_width {
                                4 => GprWidth::W32,
                                8 => GprWidth::W64,
                                _ => {
                                    return Err(CallError::Unsupported(
                                        "this stack argument width",
                                    ));
                                }
                            },
                            src: scratch_gp,
                            base: Gpr::Rsp,
                            disp: offset,
                        });
                    }
                    Bank::Fp => {
                        if argument.value == CValue::V128 {
                            if offset % 16 != 0 {
                                return Err(CallError::Alignment(offset));
                            }
                            let slot = match (argument.source, staged_slot) {
                                (_, Some(disp)) => GprInst::VecMove {
                                    dst: scratch_fp,
                                    src: VecOperand::Memory {
                                        base: Gpr::Rbp,
                                        disp,
                                    },
                                    aligned: false,
                                },
                                (CallSource::Stack { disp }, None) => GprInst::VecMove {
                                    dst: scratch_fp,
                                    src: VecOperand::Memory {
                                        base: Gpr::Rbp,
                                        disp,
                                    },
                                    aligned: false,
                                },
                                _ => {
                                    return Err(CallError::Unsupported(
                                        "this vector stack argument source",
                                    ));
                                }
                            };
                            setup.push(slot);
                            setup.push(GprInst::VecStore {
                                src: scratch_fp,
                                base: Gpr::Rsp,
                                disp: offset,
                                aligned: false,
                            });
                        } else {
                            let slot = match staged_slot {
                                Some(disp) => GprInst::FpMove {
                                    dst: scratch_fp,
                                    src: FpOperand::Memory {
                                        base: Gpr::Rbp,
                                        disp,
                                    },
                                },
                                None => match argument.source {
                                    CallSource::Stack { disp } => GprInst::FpMove {
                                        dst: scratch_fp,
                                        src: FpOperand::Memory {
                                            base: Gpr::Rbp,
                                            disp,
                                        },
                                    },
                                    _ => {
                                        return Err(CallError::Unsupported(
                                            "this floating stack argument source",
                                        ));
                                    }
                                },
                            };
                            setup.push(slot);
                            setup.push(GprInst::FpStore {
                                src: scratch_fp,
                                base: Gpr::Rsp,
                                disp: offset,
                            });
                        }
                    }
                }
            }
        }
    }

    let mut restore = Vec::new();
    for (register, disp) in preserved_gp {
        restore.push(GprInst::Load {
            width: GprWidth::W64,
            dst: *register,
            base: Gpr::Rbp,
            disp: *disp,
        });
    }
    for (register, disp) in preserved_fp {
        restore.push(GprInst::FpMove {
            dst: *register,
            src: FpOperand::Memory {
                base: Gpr::Rbp,
                disp: *disp,
            },
        });
    }

    Ok(CallSequence {
        plan,
        setup,
        call: GprInst::Call(callee),
        restore,
        preserved_gp: preserved_gp.to_vec(),
        preserved_fp: preserved_fp.to_vec(),
        staged,
    })
}

/// What one callback observed and returned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallbackRecord {
    pub gp_args: Vec<u64>,
    pub fp_args: Vec<u64>,
    pub float_args: Vec<u64>,
    pub vec_args: Vec<u128>,
    pub stack_args: Vec<u64>,
    pub gp_return: Vec<u64>,
    pub fp_return: Vec<u64>,
    pub vec_return: Vec<u128>,
    pub gp_clobbers: Vec<(Gpr, u64)>,
    pub fp_clobbers: Vec<(Xmm, u64)>,
    pub children: Vec<CallbackRecord>,
    /// Fully marshaled nested calls, each with its own setup, record, and
    /// restore. The depth limit applies to every nesting level.
    pub nested_calls: Vec<(CallSequence, CallbackRecord)>,
    pub exception: Option<u64>,
    pub cancel: bool,
}

/// The exact visible state immediately before the call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeoptState {
    pub regs: [u64; 16],
    pub fregs: [u64; 16],
    pub flags: ModelFlags,
    pub memory: BTreeMap<i64, u64>,
}

impl DeoptState {
    #[must_use]
    pub fn capture(machine: &Machine) -> Self {
        Self {
            regs: machine.regs,
            fregs: machine.fregs,
            flags: machine.flags,
            memory: machine.memory.clone(),
        }
    }
}

/// The observed arguments and the pre-call state for deopt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallObservation {
    pub deopt: DeoptState,
    pub gp_args: Vec<u64>,
    pub fp_args: Vec<u64>,
    pub float_args: Vec<u64>,
    pub vec_args: Vec<u128>,
    pub stack_args: Vec<u64>,
    pub records: usize,
}

struct ObservedArguments {
    gp: Vec<u64>,
    fp: Vec<u64>,
    float: Vec<u64>,
    vec: Vec<u128>,
    stack: Vec<u64>,
}

fn read_arguments(plan: &CCallPlan, machine: &Machine) -> Result<ObservedArguments, CallError> {
    let mut observed = ObservedArguments {
        gp: Vec::new(),
        fp: Vec::new(),
        float: Vec::new(),
        vec: Vec::new(),
        stack: Vec::new(),
    };
    for place in &plan.args {
        match *place {
            CPlace::Reg { tmp, width } => match (tmp.bank, width) {
                (Bank::Gp, _) => observed.gp.push(machine.regs[tmp.index as usize]),
                (Bank::Fp, 4) => observed
                    .float
                    .push(machine.fregs[tmp.index as usize] & 0xffff_ffff),
                (Bank::Fp, 16) => observed.vec.push(machine.vregs[tmp.index as usize]),
                (Bank::Fp, _) => observed.fp.push(machine.fregs[tmp.index as usize]),
            },
            CPlace::Stack {
                bank,
                offset,
                width,
                ..
            } => {
                let address =
                    (machine.regs[Gpr::Rsp.code() as usize] as i64).wrapping_add(i64::from(offset));
                let value = machine.memory.get(&address).copied().unwrap_or(0);
                match (bank, width) {
                    (Bank::Fp, 16) => {
                        let high = machine.memory.get(&(address + 8)).copied().unwrap_or(0);
                        observed
                            .vec
                            .push(u128::from(value) | (u128::from(high) << 64));
                    }
                    (Bank::Fp, 4) => observed.stack.push(value),
                    _ => observed.stack.push(value),
                }
            }
        }
    }
    Ok(observed)
}

fn apply_record(
    machine: &mut Machine,
    record: &CallbackRecord,
    depth: usize,
    applied: &mut usize,
) -> Result<(), CallError> {
    if depth > MAX_CALL_DEPTH || *applied >= MAX_CALLBACK_RECORDS {
        return Err(if depth > MAX_CALL_DEPTH {
            CallError::Depth
        } else {
            CallError::Records
        });
    }
    *applied += 1;
    for child in &record.children {
        apply_record(machine, child, depth + 1, applied)?;
    }
    if let Some(&value) = record.gp_return.first() {
        machine.set_gp(Gpr::Rax, value);
    }
    if let Some(&value) = record.gp_return.get(1) {
        machine.set_gp(Gpr::Rdx, value);
    }
    for (index, value) in record.fp_return.iter().enumerate() {
        if let Ok(register) = xmm_from_index(index as u32) {
            machine.set_xmm(register, *value);
        }
    }
    for &(register, value) in &record.gp_clobbers {
        machine.set_gp(register, value);
    }
    for &(register, value) in &record.fp_clobbers {
        machine.set_xmm(register, value);
    }
    for (index, value) in record.vec_return.iter().enumerate() {
        if let Ok(register) = xmm_from_index(index as u32) {
            machine.set_vector(register, *value);
        }
    }
    if record.cancel {
        return Err(CallError::Cancelled);
    }
    if let Some(payload) = record.exception {
        return Err(CallError::CallbackException(payload));
    }
    Ok(())
}

/// Run setup, compare the observed arguments, apply the callback record, run
/// restore, and verify every preserved caller register against the saved
/// state.
#[must_use = "simulation errors are returned, not logged"]
pub fn simulate_call(
    sequence: &CallSequence,
    machine: &mut Machine,
    record: &CallbackRecord,
) -> Result<CallObservation, CallError> {
    let mut applied = 0usize;
    simulate_at(sequence, machine, record, 0, &mut applied)
}

fn simulate_at(
    sequence: &CallSequence,
    machine: &mut Machine,
    record: &CallbackRecord,
    depth: usize,
    applied: &mut usize,
) -> Result<CallObservation, CallError> {
    if depth > MAX_CALL_DEPTH {
        return Err(CallError::Depth);
    }
    let rsp = machine.regs[Gpr::Rsp.code() as usize];
    if sequence
        .plan
        .args
        .iter()
        .any(|place| matches!(place, CPlace::Stack { width: 16, .. }))
        && !rsp.is_multiple_of(16)
    {
        return Err(CallError::StackAlignment(rsp));
    }
    machine.execute(&sequence.setup)?;
    let deopt = DeoptState::capture(machine);
    let observed = read_arguments(&sequence.plan, machine)?;
    let result = (|| {
        if !record.gp_args.is_empty() && record.gp_args != observed.gp {
            return Err(CallError::CallbackArgument { index: 0 });
        }
        if !record.fp_args.is_empty() && record.fp_args != observed.fp {
            return Err(CallError::CallbackArgument { index: 0 });
        }
        if !record.float_args.is_empty() && record.float_args != observed.float {
            return Err(CallError::CallbackArgument { index: 0 });
        }
        if !record.vec_args.is_empty() && record.vec_args != observed.vec {
            return Err(CallError::CallbackArgument { index: 0 });
        }
        if !record.stack_args.is_empty() && record.stack_args != observed.stack {
            return Err(CallError::CallbackArgument { index: 0 });
        }
        for (nested, nested_record) in &record.nested_calls {
            simulate_at(nested, machine, nested_record, depth + 1, applied)?;
        }
        apply_record(machine, record, depth, applied)
    })();
    if let Err(error) = result {
        let _ = machine.execute(&sequence.restore);
        return Err(error);
    }
    machine.execute(&sequence.restore)?;
    for (index, (register, disp)) in sequence.preserved_gp.iter().enumerate() {
        let address =
            (machine.regs[Gpr::Rbp.code() as usize] as i64).wrapping_add(i64::from(*disp));
        let value = machine.memory.get(&address).copied().unwrap_or(0);
        if value != deopt.regs[*register as usize] {
            return Err(CallError::Preserved { index });
        }
    }
    for (index, (register, disp)) in sequence.preserved_fp.iter().enumerate() {
        let address =
            (machine.regs[Gpr::Rbp.code() as usize] as i64).wrapping_add(i64::from(*disp));
        let value = machine.memory.get(&address).copied().unwrap_or(0);
        if value != deopt.fregs[register.code() as usize] {
            return Err(CallError::Preserved { index });
        }
    }
    Ok(CallObservation {
        deopt,
        gp_args: observed.gp,
        fp_args: observed.fp,
        float_args: observed.float,
        vec_args: observed.vec,
        stack_args: observed.stack,
        records: *applied,
    })
}
