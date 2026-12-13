// Adapted from WebKit Source/JavaScriptCore/b3/air/AirCCallingConvention.cpp
// (separate GP and FP counts, six integer and eight scalar FP argument
// registers, then 8-byte stack slots, and the rax / xmm0 / rax+rdx results),
// AirCCallingConvention.h (how many registers one value uses),
// AirCCallSpecial.h and AirCCallSpecial.cpp (r10 is not an argument
// register; the scalar clobber set drops rax, rdx, and xmm0),
// jit/GPRInfo.h and jit/FPRInfo.h (the SysV register numbers), and
// b3/B3Type.h (scalar byte sizes).
// See air/WEBKIT-LICENSES for the original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Scalar Linux x86-64 System V placement for one C call.
//!
//! Integer and floating-point arguments are counted separately. The first
//! six integer arguments use rdi, rsi, rdx, rcx, r8, and r9. The first
//! eight scalar floating-point arguments use xmm0 through xmm7. Each later
//! argument takes its own 8-byte stack slot, including Int32 and Float.
//! The slot is aligned to 8 bytes and the outgoing area is rounded up to
//! the 16-byte stack alignment. [`layout_frame`](super::layout_frame) turns those `callArg`
//! offsets into frame-pointer addresses.
//!
//! A void result uses no register. Int32 and Int64 return in rax. Float
//! and Double return in xmm0. The only tuple is an integer and a pointer,
//! returned in rax and rdx, both moved as 8 bytes. ARM64 Darwin packs
//! arguments to their natural alignment; that convention is rejected, as
//! are Windows, vectors, and a tuple used as an argument.
//!
//! [`marshal_c_call`] plans the copies into those places, and the copies
//! out of the result registers, with the existing shuffle. The two sets
//! stay separate because the results are not available until the call
//! returns. Nothing is emitted.

use super::{
    Bank, LINUX_X64_CALLEE_SAVES, ParallelCopy, STACK_ALIGNMENT_BYTES, ShuffleError, ShuffleLoc,
    ShufflePlan, ShuffleScratch, StackAccess, Tmp, plan_shuffle,
};

/// Arguments accepted for one call. A larger list is an error.
pub const MAX_C_ARGUMENTS: usize = 64;

/// GP argument registers in System V order: rdi, rsi, rdx, rcx, r8, r9.
/// The numbers are the x86-64 register file, not the allocator's index.
pub const GP_ARGUMENT_REGISTERS: [u32; 6] = [7, 6, 2, 1, 8, 9];

/// FP argument registers xmm0 through xmm7. The xmm number is the index.
pub const FP_ARGUMENT_REGISTERS: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

/// `rax`. Integer results and the first half of the pointer pair.
pub const RETURN_GPR: u32 = 0;

/// `rdx`. The second half of the pointer pair.
pub const RETURN_GPR2: u32 = 2;

/// `xmm0`. Scalar floating-point results.
pub const RETURN_FPR: u32 = 0;

/// `r10`. `CCallSpecial` reserves this GPR. It is not an argument register.
pub const CCALL_SCRATCH_GPR: u32 = 10;

/// Caller-saved GPRs for a scalar C call, including rax and rdx.
/// rsp, rbp, rbx, and r12–r15 are excluded.
pub const SCALAR_CALLER_SAVES_GP: [u32; 9] = [0, 1, 2, 6, 7, 8, 9, 10, 11];

/// Caller-saved XMMs. No XMM is callee-saved, and xmm15 is included.
pub const SCALAR_CALLER_SAVES_FP: [u32; 16] =
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// `CCallSpecial` clobbers: the caller-saved GPRs except rax and rdx.
pub const CCALL_CLOBBERS_GP: [u32; 7] = [1, 6, 7, 8, 9, 10, 11];

/// `CCallSpecial` clobbers: the caller-saved XMMs except xmm0.
pub const CCALL_CLOBBERS_FP: [u32; 15] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

const STACK_POINTER: u32 = 4;
const FRAME_POINTER: u32 = 5;
const GP_REGISTER_COUNT: u32 = 16;
const FP_REGISTER_COUNT: u32 = 16;
const CALL_ARG_SLOT_BYTES: u32 = 8;

/// Which convention a placement request names.
///
/// Only [`CallingConvention::LinuxX64SysV`] is placed. The others exist so
/// a request for natural-alignment packing or the Windows convention fails
/// instead of silently using 8-byte slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallingConvention {
    LinuxX64SysV,
    Arm64Darwin,
    WindowsX64,
}

/// A scalar C type, plus the forms this phase rejects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CValue {
    Void,
    Int32,
    Int64,
    Float,
    Double,
    V128,
    /// A tuple. Legal only as the supported return pair, never as an argument.
    Tuple,
}

/// The C result. A pair is the one tuple shape: an integer, then a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CReturn {
    Value(CValue),
    Pair(CValue, CValue),
}

/// Where one scalar argument or result sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CPlace {
    /// A hardware register. `width` is the move width, 4 or 8.
    Reg { tmp: Tmp, width: u32 },
    /// An outgoing `callArg`. `offset` is bytes from the stack pointer.
    /// `slot` is the stack-argument ordinal used as a shuffle slot index.
    /// The slot is 8 bytes even when `width` is 4.
    Stack {
        bank: Bank,
        offset: u32,
        slot: u32,
        width: u32,
    },
}

impl CPlace {
    #[must_use]
    pub const fn width(self) -> u32 {
        match self {
            Self::Reg { width, .. } | Self::Stack { width, .. } => width,
        }
    }

    #[must_use]
    pub const fn bank(self) -> Bank {
        match self {
            Self::Reg { tmp, .. } => tmp.bank,
            Self::Stack { bank, .. } => bank,
        }
    }

    #[must_use]
    pub const fn shuffle_loc(self) -> ShuffleLoc {
        match self {
            Self::Reg { tmp, .. } => ShuffleLoc::Reg(tmp),
            Self::Stack { bank, slot, .. } => ShuffleLoc::Slot { bank, index: slot },
        }
    }
}

/// Placed arguments, results, the outgoing area, and the scalar clobbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CCallPlan {
    pub convention: CallingConvention,
    pub args: Vec<CPlace>,
    pub results: Vec<CPlace>,
    /// Unrounded end of the outgoing slots. Zero when every argument is in
    /// a register.
    pub stack_bytes: u32,
    /// `stack_bytes` rounded up to the stack alignment, or zero when there
    /// is no stack argument. This is the area [`layout_frame`](super::layout_frame) reserves
    /// for these slots when SIMD is off.
    pub call_arg_area: u32,
    /// Scalar caller-saved GPRs, including rax and rdx.
    pub caller_saves_gp: Vec<u32>,
    /// Scalar caller-saved XMMs, including xmm0 and xmm15.
    pub caller_saves_fp: Vec<u32>,
    /// Caller-saves minus rax, rdx, and xmm0. The patch always defines
    /// those three registers, so they are not extra clobbers.
    pub clobbers_gp: Vec<u32>,
    pub clobbers_fp: Vec<u32>,
}

/// Argument copies, then result copies. They are separate shuffles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CCallMoves {
    pub arguments: ShufflePlan,
    pub results: ShufflePlan,
}

/// Why a scalar C call could not be placed or marshalled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CCallError {
    Convention {
        convention: CallingConvention,
    },
    ArgLimit {
        count: usize,
    },
    VoidArgument {
        index: usize,
    },
    TupleArgument {
        index: usize,
    },
    VectorArgument {
        index: usize,
    },
    VectorReturn,
    TupleShape,
    ResultIndex {
        index: u32,
        count: u32,
    },
    /// r10 was selected as an argument register.
    ScratchArgument,
    /// A stack slot is not 8-byte aligned.
    Unaligned {
        offset: u32,
    },
    Overflow,
    Count {
        role: &'static str,
        expected: usize,
        got: usize,
    },
    Bank {
        src: ShuffleLoc,
        dst: ShuffleLoc,
    },
    /// The shuffle planner rejected a parallel copy.
    Move(ShuffleError),
}

impl std::fmt::Display for CCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Convention { convention } => match convention {
                CallingConvention::Arm64Darwin => write!(
                    f,
                    "ARM64 Darwin packs c arguments to their natural alignment, which this phase does not place"
                ),
                CallingConvention::WindowsX64 => {
                    write!(f, "Windows x64 is not the Linux x86-64 system v convention")
                }
                CallingConvention::LinuxX64SysV => {
                    write!(f, "Linux x86-64 system v could not be placed")
                }
            },
            Self::ArgLimit { count } => {
                write!(
                    f,
                    "{count} c arguments exceeds the limit of {MAX_C_ARGUMENTS}"
                )
            }
            Self::VoidArgument { index } => write!(f, "argument {index} is void"),
            Self::TupleArgument { index } => write!(f, "argument {index} is a tuple"),
            Self::VectorArgument { index } => write!(f, "argument {index} is a v128"),
            Self::VectorReturn => write!(f, "a v128 result is not a scalar c return"),
            Self::TupleShape => write!(
                f,
                "only an integer and a pointer, in rax and rdx, can be returned as a pair"
            ),
            Self::ResultIndex { index, count } => {
                write!(f, "result {index} is past the {count} c results")
            }
            Self::ScratchArgument => {
                write!(f, "r10 is the c-call scratch and cannot pass an argument")
            }
            Self::Unaligned { offset } => {
                write!(f, "call argument offset {offset} is not 8-byte aligned")
            }
            Self::Overflow => write!(f, "c argument stack offset overflowed"),
            Self::Count {
                role,
                expected,
                got,
            } => write!(f, "{role} count {got} does not match the {expected} places"),
            Self::Bank { src, dst } => write!(f, "move {src} to {dst} crosses register banks"),
            Self::Move(err) => write!(f, "c-call move failed: {err}"),
        }
    }
}

impl std::error::Error for CCallError {}

/// Place scalar arguments and the result for one C call.
///
/// The same arguments and result produce the same plan. Stack offsets are
/// suitable as [`StackAccess::call_arg`] inputs. The callee itself is not
/// an argument: the scratch GPR is only recorded so a marshalling shuffle
/// can use it.
///
/// ```
/// use jsc_rs::air::{CPlace, CReturn, CValue, CallingConvention, Tmp, place_c_call};
/// let plan = place_c_call(
///     CallingConvention::LinuxX64SysV,
///     &[CValue::Int64, CValue::Double],
///     CReturn::Value(CValue::Int32),
/// )?;
/// assert_eq!(plan.args[0], CPlace::Reg { tmp: Tmp::gp(7), width: 8 });
/// assert_eq!(plan.args[1], CPlace::Reg { tmp: Tmp::fp(0), width: 8 });
/// assert_eq!(plan.results[0], CPlace::Reg { tmp: Tmp::gp(0), width: 4 });
/// assert_eq!(plan.call_arg_area, 0);
/// assert!(plan.clobbers_gp.contains(&10));
/// assert!(!plan.clobbers_gp.contains(&0));
/// # Ok::<(), jsc_rs::air::CCallError>(())
/// ```
#[must_use = "c-call placement errors are returned, not logged"]
pub fn place_c_call(
    convention: CallingConvention,
    args: &[CValue],
    result: CReturn,
) -> Result<CCallPlan, CCallError> {
    if convention != CallingConvention::LinuxX64SysV {
        return Err(CCallError::Convention { convention });
    }
    if args.len() > MAX_C_ARGUMENTS {
        return Err(CCallError::ArgLimit { count: args.len() });
    }
    check_caller_saves()?;

    let mut gp_count = 0u32;
    let mut fp_count = 0u32;
    let mut stack_offset = 0u32;
    let mut slot = 0u32;
    let mut placed = Vec::with_capacity(args.len());
    for (index, value) in args.iter().copied().enumerate() {
        let scalar = scalar_argument(value, index)?;
        if register_available(scalar.bank, gp_count, fp_count) {
            let tmp = next_argument_register(scalar.bank, &mut gp_count, &mut fp_count)?;
            placed.push(CPlace::Reg {
                tmp,
                width: scalar.width,
            });
            continue;
        }
        stack_offset = round_up(stack_offset, CALL_ARG_SLOT_BYTES)?;
        if !stack_offset.is_multiple_of(CALL_ARG_SLOT_BYTES) {
            return Err(CCallError::Unaligned {
                offset: stack_offset,
            });
        }
        placed.push(CPlace::Stack {
            bank: scalar.bank,
            offset: stack_offset,
            slot,
            width: scalar.width,
        });
        stack_offset = stack_offset
            .checked_add(CALL_ARG_SLOT_BYTES)
            .ok_or(CCallError::Overflow)?;
        slot = slot.checked_add(1).ok_or(CCallError::Overflow)?;
    }

    let call_arg_area = round_up(stack_offset, STACK_ALIGNMENT_BYTES)?;
    Ok(CCallPlan {
        convention,
        args: placed,
        results: collect_results(result)?,
        stack_bytes: stack_offset,
        call_arg_area,
        caller_saves_gp: SCALAR_CALLER_SAVES_GP.to_vec(),
        caller_saves_fp: SCALAR_CALLER_SAVES_FP.to_vec(),
        clobbers_gp: CCALL_CLOBBERS_GP.to_vec(),
        clobbers_fp: CCALL_CLOBBERS_FP.to_vec(),
    })
}

/// The register for result `index`, matching `cCallResult`.
#[must_use = "c-call result errors are returned, not logged"]
pub fn c_call_result(result: CReturn, index: u32) -> Result<CPlace, CCallError> {
    let results = collect_results(result)?;
    let count = u32::try_from(results.len()).map_err(|_| CCallError::Overflow)?;
    results
        .get(usize::try_from(index).map_err(|_| CCallError::Overflow)?)
        .copied()
        .ok_or(CCallError::ResultIndex { index, count })
}

/// `callArg` accesses for the stack arguments, in argument order.
#[must_use]
pub fn call_arg_accesses(plan: &CCallPlan) -> Vec<StackAccess> {
    plan.args
        .iter()
        .filter_map(|place| match *place {
            CPlace::Stack { offset, width, .. } => Some(StackAccess::call_arg(offset, width)),
            CPlace::Reg { .. } => None,
        })
        .collect()
}

/// Plan copies from `sources` into the argument places, then from the
/// result registers into `result_destinations`.
///
/// An empty destination list leaves the result shuffle empty. A source or
/// destination that is already the assigned location is dropped by the
/// shuffle. A bank mismatch is rejected here. A cycle or a stack-to-stack
/// copy that the shuffle cannot plan is returned as [`CCallError::Move`].
#[must_use = "c-call marshalling errors are returned, not logged"]
pub fn marshal_c_call(
    plan: &CCallPlan,
    sources: &[ShuffleLoc],
    result_destinations: &[ShuffleLoc],
    scratch: &ShuffleScratch,
) -> Result<CCallMoves, CCallError> {
    if sources.len() != plan.args.len() {
        return Err(CCallError::Count {
            role: "argument",
            expected: plan.args.len(),
            got: sources.len(),
        });
    }
    if !result_destinations.is_empty() && result_destinations.len() != plan.results.len() {
        return Err(CCallError::Count {
            role: "result",
            expected: plan.results.len(),
            got: result_destinations.len(),
        });
    }

    let mut argument_copies = Vec::with_capacity(sources.len());
    for (&src, place) in sources.iter().zip(&plan.args) {
        argument_copies.push(copy_into(src, *place)?);
    }
    let arguments = plan_shuffle(&argument_copies, scratch).map_err(CCallError::Move)?;

    let mut result_copies = Vec::with_capacity(result_destinations.len());
    for (&dst, place) in result_destinations.iter().zip(&plan.results) {
        let src = place.shuffle_loc();
        if src.bank() != dst.bank() {
            return Err(CCallError::Bank { src, dst });
        }
        result_copies.push(ParallelCopy {
            src,
            dst,
            width: place.width(),
        });
    }
    let results = plan_shuffle(&result_copies, scratch).map_err(CCallError::Move)?;
    Ok(CCallMoves { arguments, results })
}

struct Scalar {
    bank: Bank,
    width: u32,
}

fn scalar_argument(value: CValue, index: usize) -> Result<Scalar, CCallError> {
    match value {
        CValue::Void => Err(CCallError::VoidArgument { index }),
        CValue::Tuple => Err(CCallError::TupleArgument { index }),
        CValue::V128 => Err(CCallError::VectorArgument { index }),
        CValue::Int32 => Ok(Scalar {
            bank: Bank::Gp,
            width: 4,
        }),
        CValue::Int64 => Ok(Scalar {
            bank: Bank::Gp,
            width: 8,
        }),
        CValue::Float => Ok(Scalar {
            bank: Bank::Fp,
            width: 4,
        }),
        CValue::Double => Ok(Scalar {
            bank: Bank::Fp,
            width: 8,
        }),
    }
}

fn register_available(bank: Bank, gp_count: u32, fp_count: u32) -> bool {
    match bank {
        Bank::Gp => usize::try_from(gp_count)
            .ok()
            .is_some_and(|count| count < GP_ARGUMENT_REGISTERS.len()),
        Bank::Fp => usize::try_from(fp_count)
            .ok()
            .is_some_and(|count| count < FP_ARGUMENT_REGISTERS.len()),
    }
}

fn next_argument_register(
    bank: Bank,
    gp_count: &mut u32,
    fp_count: &mut u32,
) -> Result<Tmp, CCallError> {
    match bank {
        Bank::Gp => {
            let index = usize::try_from(*gp_count).map_err(|_| CCallError::Overflow)?;
            let reg = GP_ARGUMENT_REGISTERS
                .get(index)
                .copied()
                .ok_or(CCallError::Overflow)?;
            *gp_count = gp_count.checked_add(1).ok_or(CCallError::Overflow)?;
            if reg == CCALL_SCRATCH_GPR {
                return Err(CCallError::ScratchArgument);
            }
            Ok(Tmp::gp(reg))
        }
        Bank::Fp => {
            let index = usize::try_from(*fp_count).map_err(|_| CCallError::Overflow)?;
            let reg = FP_ARGUMENT_REGISTERS
                .get(index)
                .copied()
                .ok_or(CCallError::Overflow)?;
            *fp_count = fp_count.checked_add(1).ok_or(CCallError::Overflow)?;
            Ok(Tmp::fp(reg))
        }
    }
}

fn collect_results(result: CReturn) -> Result<Vec<CPlace>, CCallError> {
    match result {
        CReturn::Value(CValue::Void) => Ok(Vec::new()),
        CReturn::Value(CValue::V128) => Err(CCallError::VectorReturn),
        CReturn::Value(CValue::Tuple) => Err(CCallError::TupleShape),
        CReturn::Value(CValue::Int32) => Ok(vec![reg_place(Bank::Gp, RETURN_GPR, 4)]),
        CReturn::Value(CValue::Int64) => Ok(vec![reg_place(Bank::Gp, RETURN_GPR, 8)]),
        CReturn::Value(CValue::Float) => Ok(vec![reg_place(Bank::Fp, RETURN_FPR, 4)]),
        CReturn::Value(CValue::Double) => Ok(vec![reg_place(Bank::Fp, RETURN_FPR, 8)]),
        CReturn::Pair(first, second) => {
            if !is_int(first) || second != CValue::Int64 {
                return Err(CCallError::TupleShape);
            }
            Ok(vec![
                reg_place(Bank::Gp, RETURN_GPR, 8),
                reg_place(Bank::Gp, RETURN_GPR2, 8),
            ])
        }
    }
}

fn is_int(value: CValue) -> bool {
    matches!(value, CValue::Int32 | CValue::Int64)
}

fn reg_place(bank: Bank, index: u32, width: u32) -> CPlace {
    let tmp = match bank {
        Bank::Gp => Tmp::gp(index),
        Bank::Fp => Tmp::fp(index),
    };
    CPlace::Reg { tmp, width }
}

fn copy_into(src: ShuffleLoc, place: CPlace) -> Result<ParallelCopy, CCallError> {
    let dst = place.shuffle_loc();
    if src.bank() != dst.bank() {
        return Err(CCallError::Bank { src, dst });
    }
    Ok(ParallelCopy {
        src,
        dst,
        width: place.width(),
    })
}

fn round_up(value: u32, alignment: u32) -> Result<u32, CCallError> {
    debug_assert!(alignment.is_power_of_two());
    let mask = alignment - 1;
    if value & mask == 0 {
        return Ok(value);
    }
    let add = alignment - (value & mask);
    value.checked_add(add).ok_or(CCallError::Overflow)
}

fn check_caller_saves() -> Result<(), CCallError> {
    let mut gp = [false; GP_REGISTER_COUNT as usize];
    for &reg in &SCALAR_CALLER_SAVES_GP {
        if reg >= GP_REGISTER_COUNT || reg == STACK_POINTER || reg == FRAME_POINTER {
            return Err(CCallError::Overflow);
        }
        if LINUX_X64_CALLEE_SAVES.contains(&reg) {
            return Err(CCallError::Overflow);
        }
        gp[reg as usize] = true;
    }
    for reg in 0..GP_REGISTER_COUNT {
        let saved = gp[reg as usize];
        let excluded =
            reg == STACK_POINTER || reg == FRAME_POINTER || LINUX_X64_CALLEE_SAVES.contains(&reg);
        if saved == excluded {
            return Err(CCallError::Overflow);
        }
    }
    if SCALAR_CALLER_SAVES_FP.len() != usize::try_from(FP_REGISTER_COUNT).unwrap_or(0) {
        return Err(CCallError::Overflow);
    }
    for (index, &reg) in SCALAR_CALLER_SAVES_FP.iter().enumerate() {
        if u32::try_from(index).ok() != Some(reg) {
            return Err(CCallError::Overflow);
        }
    }
    for &reg in &CCALL_CLOBBERS_GP {
        if !SCALAR_CALLER_SAVES_GP.contains(&reg) || reg == RETURN_GPR || reg == RETURN_GPR2 {
            return Err(CCallError::Overflow);
        }
    }
    for &reg in &SCALAR_CALLER_SAVES_GP {
        let dropped = reg == RETURN_GPR || reg == RETURN_GPR2;
        if dropped == CCALL_CLOBBERS_GP.contains(&reg) {
            return Err(CCallError::Overflow);
        }
    }
    for &reg in &CCALL_CLOBBERS_FP {
        if !SCALAR_CALLER_SAVES_FP.contains(&reg) || reg == RETURN_FPR {
            return Err(CCallError::Overflow);
        }
    }
    for &reg in &SCALAR_CALLER_SAVES_FP {
        let dropped = reg == RETURN_FPR;
        if dropped == CCALL_CLOBBERS_FP.contains(&reg) {
            return Err(CCallError::Overflow);
        }
    }
    Ok(())
}
