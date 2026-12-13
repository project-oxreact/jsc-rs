// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! A bounded, independent AArch64 decoder and execution model for the words
//! this backend emits.
//!
//! The emulator reads `LoweredFunction::bytes` as little-endian instruction
//! words and interprets the subset the lowerer produces: add/sub immediate and
//! shifted register, logical shifted register, move-wide, multiply/divide,
//! shifts, compare/cset, `cbz`/`cbnz`, `b`/`b.cond`, `bl`, `ret`, `brk`, scalar
//! FP moves/conversions, and zero- or sign-extending GPR loads and stores. It
//! models two memory regions — a fixed stack below a separate linear-memory
//! image — so a wrong memory base or a missing bounds guard shows up as a trap
//! here. Calls, traps and `memory.grow` carry exact fuel, Wasm trap PCs and a
//! call stack. It executes no native code, allocates no executable memory, and
//! is bounded by a step limit.

use super::lower::{CallSite, GrowthSite, LoweredFunction, ModulePlan, TrapKind, TrapSite};
use crate::wasm_module::ValType;

/// Default maximum number of instructions one emulation may execute.
pub const DEFAULT_STEP_LIMIT: usize = 1_000_000;

/// Smallest stack region reserved for frames.
const MIN_STACK_BYTES: usize = 64 * 1024;
/// Hard upper bound on the modeled stack.
const MAX_STACK_BYTES: usize = 4 * 1024 * 1024;
/// Bound on recursive Wasm calls in the model.
const MAX_CALL_DEPTH: usize = 64;

/// One active Wasm call edge, for a trap report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallFrame {
    /// Callee defined-function index.
    pub callee: u32,
    /// Byte offset of the `bl` in the caller.
    pub pc: usize,
    /// Wasm offset of the `call` in the caller.
    pub wasm_offset: usize,
    /// Fuel consumed before the call.
    pub fuel: usize,
}

/// Why emulation stopped without a normal return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmuError {
    /// An instruction word is outside the modeled subset.
    Unsupported { pc: usize, word: u32 },
    /// A load or store left its region.
    OutOfBounds { pc: usize, address: u64, size: u64 },
    /// A division by zero reached the divider (the guard failed).
    DivisionByZero { pc: usize },
    /// The step limit was reached.
    StepLimit,
    /// The frame does not fit the bounded stack.
    StackTooLarge,
    /// `brk` with a matching trap site.
    Trap {
        pc: usize,
        wasm_offset: usize,
        kind: TrapKind,
        call_stack: Vec<CallFrame>,
        /// Instructions executed before the trap.
        fuel: usize,
    },
    /// `brk` without a matching site.
    UnknownTrap {
        pc: usize,
        wasm_offset: usize,
        fuel: usize,
    },
    /// A call site has no callee in the supplied function list.
    MissingCallee { pc: usize, callee: usize },
    /// A call site's recorded signature does not match the callee.
    CallSignature { pc: usize },
    /// Recursive calls exceeded the model's depth bound.
    CallDepth,
    /// An entry argument count does not match the function signature.
    ArgumentCount { expected: usize, found: usize },
    /// An entry argument does not fit its declared type.
    ArgumentType {
        index: usize,
        expected: ValType,
        value: i64,
    },
    /// The requested export is not a function export.
    MissingExport,
}

/// A normal return: the value in `x0` and the number of instructions run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Emulation {
    /// `x0` at `ret`.
    pub value: u64,
    /// Instructions executed, including the prologue and epilogue.
    pub steps: usize,
    /// Direct calls executed.
    pub calls: usize,
    /// Linear-memory length at return, in bytes.
    pub memory_len: usize,
}

/// Executes `lowered` with `args` (parameters after the memory base/length) and
/// a linear-memory image. Stores are written back to `linear`.
pub fn run(
    lowered: &LoweredFunction,
    linear: &mut [u8],
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    run_with_callees(lowered, &[], linear, args, step_limit)
}

/// Like [`run`], but resolves direct calls against `callees` (indexed by the
/// module's defined-function index).
pub fn run_with_callees(
    lowered: &LoweredFunction,
    callees: &[LoweredFunction],
    linear: &mut [u8],
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    run_with_callees_memory(lowered, callees, linear, linear.len(), args, step_limit)
}

/// Like [`run_with_callees`], but the caller supplies the initial linear-memory
/// length and the slice is treated as the maximum capacity. `memory.grow` may
/// extend the length up to the slice capacity; [`Emulation::memory_len`]
/// reports the final length.
pub fn run_with_callees_memory(
    lowered: &LoweredFunction,
    callees: &[LoweredFunction],
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    check_arguments(lowered, args)?;
    if initial_len > linear.len() {
        return Err(EmuError::OutOfBounds {
            pc: 0,
            address: initial_len as u64,
            size: 0,
        });
    }
    let max_linear_len = linear.len() as u64;
    let frame = lowered.layout.bytes as usize;
    let stack_bytes = frame
        .checked_add(4096)
        .ok_or(EmuError::StackTooLarge)?
        .max(MIN_STACK_BYTES)
        .next_multiple_of(16);
    if stack_bytes > MAX_STACK_BYTES {
        return Err(EmuError::StackTooLarge);
    }
    let linear_base = stack_bytes as u64;
    let mut linear_len = initial_len as u64;
    let mut memory = vec![0u8; stack_bytes + linear.len()];
    memory[stack_bytes..stack_bytes + initial_len].copy_from_slice(&linear[..initial_len]);

    let mut x = [0u64; 31];
    let mut fp = [0u64; 32];
    let mut sp = linear_base;
    let mut nzcv = 0u8;
    x[0] = linear_base;
    x[1] = linear_len;
    for (index, (&arg, &ty)) in args.iter().zip(lowered.params.iter()).take(6).enumerate() {
        // `i32` parameters arrive in `w` registers, so their upper halves are
        // zero. `i64` parameters keep all 64 bits.
        x[2 + index] = match ty {
            ValType::I32 => u64::from(arg as u32),
            _ => arg as u64,
        };
    }

    let mut steps = 0usize;
    let mut calls = 0usize;
    let mut call_stack = Vec::new();
    let outcome = execute_function(
        lowered,
        callees,
        &mut x,
        &mut fp,
        &mut sp,
        &mut nzcv,
        &mut memory,
        stack_bytes,
        linear_base,
        &mut linear_len,
        max_linear_len,
        step_limit,
        &mut steps,
        &mut calls,
        &mut call_stack,
        0,
    );
    linear.copy_from_slice(&memory[stack_bytes..]);
    outcome
}

/// Runs a function export from a module plan, checking the entry signature.
pub fn run_module(
    plan: &ModulePlan,
    export: &str,
    linear: &mut [u8],
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    run_module_memory(plan, export, linear, linear.len(), args, step_limit)
}

/// Like [`run_module`], but with an explicit initial linear-memory length.
pub fn run_module_memory(
    plan: &ModulePlan,
    export: &str,
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    let function = plan.export(export).ok_or(EmuError::MissingExport)?;
    run_with_callees_memory(
        function,
        &plan.functions,
        linear,
        initial_len,
        args,
        step_limit,
    )
}

/// Runs a defined function from a module plan by index, checking its signature.
pub fn run_module_function(
    plan: &ModulePlan,
    index: u32,
    linear: &mut [u8],
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    run_module_function_memory(plan, index, linear, linear.len(), args, step_limit)
}

/// Like [`run_module_function`], but with an explicit initial memory length.
pub fn run_module_function_memory(
    plan: &ModulePlan,
    index: u32,
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    let function = plan.function(index).ok_or(EmuError::MissingExport)?;
    run_with_callees_memory(
        function,
        &plan.functions,
        linear,
        initial_len,
        args,
        step_limit,
    )
}

fn check_arguments(function: &LoweredFunction, args: &[i64]) -> Result<(), EmuError> {
    if args.len() != function.params.len() {
        return Err(EmuError::ArgumentCount {
            expected: function.params.len(),
            found: args.len(),
        });
    }
    for (index, (&arg, &ty)) in args.iter().zip(function.params.iter()).enumerate() {
        match ty {
            ValType::I32 if arg < i64::from(i32::MIN) || arg > i64::from(i32::MAX) => {
                return Err(EmuError::ArgumentType {
                    index,
                    expected: ty,
                    value: arg,
                });
            }
            ValType::I32 | ValType::I64 => {}
            _ => {
                return Err(EmuError::ArgumentType {
                    index,
                    expected: ty,
                    value: arg,
                });
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn execute_function(
    lowered: &LoweredFunction,
    callees: &[LoweredFunction],
    x: &mut [u64; 31],
    fp: &mut [u64; 32],
    sp: &mut u64,
    nzcv: &mut u8,
    memory: &mut [u8],
    stack_bytes: usize,
    linear_base: u64,
    linear_len: &mut u64,
    max_linear_len: u64,
    step_limit: usize,
    steps: &mut usize,
    calls: &mut usize,
    call_stack: &mut Vec<CallFrame>,
    depth: usize,
) -> Result<Emulation, EmuError> {
    let mut pc = 0usize;
    loop {
        if *steps >= step_limit {
            return Err(EmuError::StepLimit);
        }
        *steps += 1;
        let Some(word_bytes) = lowered.bytes.get(pc..pc + 4) else {
            return Err(EmuError::Unsupported { pc, word: 0 });
        };
        let word = u32::from_le_bytes([word_bytes[0], word_bytes[1], word_bytes[2], word_bytes[3]]);
        let step = match execute(
            word,
            pc,
            x,
            fp,
            sp,
            nzcv,
            memory,
            stack_bytes,
            linear_base,
            *linear_len,
            &lowered.traps,
            &lowered.calls,
            &lowered.growths,
            call_stack,
        ) {
            Ok(step) => step,
            Err(mut error) => {
                match &mut error {
                    EmuError::Trap { fuel, .. } | EmuError::UnknownTrap { fuel, .. } => {
                        *fuel = *steps;
                    }
                    _ => {}
                }
                return Err(error);
            }
        };
        match step {
            Step::Next => pc += 4,
            Step::Branch(offset) => {
                let next = pc as i64 + offset;
                if next < 0 || next as usize + 4 > lowered.bytes.len() || next % 4 != 0 {
                    return Err(EmuError::Unsupported { pc, word });
                }
                pc = next as usize;
            }
            Step::Call {
                callee,
                arguments,
                result,
                wasm_offset,
            } => {
                if depth >= MAX_CALL_DEPTH {
                    return Err(EmuError::CallDepth);
                }
                let callee_function = callees
                    .get(callee)
                    .ok_or(EmuError::MissingCallee { pc, callee })?;
                if callee_function.params.len() as u32 != arguments
                    || callee_function.result != result
                {
                    return Err(EmuError::CallSignature { pc });
                }
                *calls += 1;
                call_stack.push(CallFrame {
                    callee: callee as u32,
                    pc,
                    wasm_offset,
                    fuel: *steps,
                });
                let outcome = execute_function(
                    callee_function,
                    callees,
                    x,
                    fp,
                    sp,
                    nzcv,
                    memory,
                    stack_bytes,
                    linear_base,
                    linear_len,
                    max_linear_len,
                    step_limit,
                    steps,
                    calls,
                    call_stack,
                    depth + 1,
                );
                call_stack.pop();
                outcome?;
                pc += 4;
            }
            Step::Grow => {
                let delta = x[0] as u32 as u64;
                let old_pages = *linear_len / 65536;
                let new_len = delta
                    .checked_mul(65536)
                    .and_then(|growth| linear_len.checked_add(growth));
                if let Some(new_len) = new_len
                    && new_len <= max_linear_len
                    && new_len / 65536 <= 65536
                {
                    *linear_len = new_len;
                    x[0] = old_pages;
                    x[1] = new_len;
                } else {
                    x[0] = u64::from(u32::MAX);
                    x[1] = *linear_len;
                }
                pc += 4;
            }
            Step::Return => {
                return Ok(Emulation {
                    value: x[0],
                    steps: *steps,
                    calls: *calls,
                    memory_len: *linear_len as usize,
                });
            }
        }
    }
}

enum Step {
    Next,
    Branch(i64),
    Call {
        callee: usize,
        arguments: u32,
        result: Option<ValType>,
        wasm_offset: usize,
    },
    Grow,
    Return,
}

#[allow(clippy::too_many_arguments)]
fn execute(
    word: u32,
    pc: usize,
    x: &mut [u64; 31],
    fp: &mut [u64; 32],
    sp: &mut u64,
    nzcv: &mut u8,
    memory: &mut [u8],
    stack_bytes: usize,
    linear_base: u64,
    linear_len: u64,
    traps: &[TrapSite],
    calls: &[CallSite],
    growths: &[GrowthSite],
    call_stack: &[CallFrame],
) -> Result<Step, EmuError> {
    if word == 0xd503_201f {
        return Ok(Step::Next); // nop
    }
    // ret
    if word & 0xffff_fc1f == 0xd65f_0000 {
        return Ok(Step::Return);
    }
    // brk
    if word & 0xffe0_001f == 0xd420_0000 {
        return match traps.iter().find(|site| site.offset == pc) {
            Some(site) => Err(EmuError::Trap {
                pc,
                wasm_offset: site.wasm_offset,
                kind: site.kind,
                call_stack: call_stack.to_vec(),
                fuel: 0,
            }),
            None => Err(EmuError::UnknownTrap {
                pc,
                wasm_offset: usize::MAX,
                fuel: 0,
            }),
        };
    }
    // b / bl
    if word & 0x7c00_0000 == 0x1400_0000 {
        if word & 0x8000_0000 != 0 {
            if growths.iter().any(|site| site.offset == pc) {
                return Ok(Step::Grow);
            }
            if let Some(site) = calls.iter().find(|site| site.offset == pc) {
                return Ok(Step::Call {
                    callee: site.callee as usize,
                    arguments: site.arguments,
                    result: site.result,
                    wasm_offset: site.wasm_offset,
                });
            }
            return Err(EmuError::Unsupported { pc, word }); // unrecorded bl
        }
        let offset = sign_extend(word & 0x03ff_ffff, 26) << 2;
        return Ok(Step::Branch(offset));
    }
    // cbz / cbnz
    if word & 0x7e00_0000 == 0x3400_0000 {
        let size = word >> 31;
        let nonzero = (word >> 24) & 1 == 1;
        let rt = word & 0x1f;
        let value = read_reg(x, *sp, rt, false);
        let zero = if size == 1 {
            value == 0
        } else {
            value as u32 == 0
        };
        let take = if nonzero { !zero } else { zero };
        if take {
            let offset = sign_extend((word >> 5) & 0x7ffff, 19) << 2;
            return Ok(Step::Branch(offset));
        }
        return Ok(Step::Next);
    }
    // b.cond
    if word & 0xff00_0000 == 0x5400_0000 {
        let offset = sign_extend((word >> 5) & 0x7ffff, 19) << 2;
        if condition(*nzcv, (word & 0xf) as u8) {
            return Ok(Step::Branch(offset));
        }
        return Ok(Step::Next);
    }
    // fmov dD, dS
    if word & 0xffff_fc00 == 0x1e60_4000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        fp[rd as usize] = fp[rn as usize];
        return Ok(Step::Next);
    }
    // fmov dD, xS
    if word & 0xffff_fc00 == 0x9e67_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        fp[rd as usize] = read_reg(x, *sp, rn, false);
        return Ok(Step::Next);
    }
    // fmov xD, dS
    if word & 0xffff_fc00 == 0x9e66_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        write_reg(x, sp, rd, fp[rn as usize], false);
        return Ok(Step::Next);
    }
    // frintz dD, dS
    if word & 0xffff_fc00 == 0x1e65_c000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        fp[rd as usize] = f64::from_bits(fp[rn as usize]).trunc().to_bits();
        return Ok(Step::Next);
    }
    // scvtf dD, wS / xS
    if word & 0xffff_fc00 == 0x1e62_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        fp[rd as usize] = ((x[rn as usize] as u32) as i32 as f64).to_bits();
        return Ok(Step::Next);
    }
    if word & 0xffff_fc00 == 0x9e62_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        fp[rd as usize] = (x[rn as usize] as i64 as f64).to_bits();
        return Ok(Step::Next);
    }
    // ucvtf dD, wS / xS
    if word & 0xffff_fc00 == 0x1e63_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        fp[rd as usize] = ((x[rn as usize] as u32) as f64).to_bits();
        return Ok(Step::Next);
    }
    if word & 0xffff_fc00 == 0x9e63_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        fp[rd as usize] = (x[rn as usize] as f64).to_bits();
        return Ok(Step::Next);
    }
    // fcvtzs wD, dS / xD, dS
    if word & 0xffff_fc00 == 0x1e78_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let value = f64::from_bits(fp[rn as usize]);
        x[rd as usize] = u64::from(value as i32 as u32);
        return Ok(Step::Next);
    }
    if word & 0xffff_fc00 == 0x9e78_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let value = f64::from_bits(fp[rn as usize]);
        x[rd as usize] = value as i64 as u64;
        return Ok(Step::Next);
    }
    // fcvtzu wD, dS / xD, dS
    if word & 0xffff_fc00 == 0x1e79_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let value = f64::from_bits(fp[rn as usize]);
        x[rd as usize] = u64::from(value as u32);
        return Ok(Step::Next);
    }
    if word & 0xffff_fc00 == 0x9e79_0000 {
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let value = f64::from_bits(fp[rn as usize]);
        x[rd as usize] = value as u64;
        return Ok(Step::Next);
    }
    // fcmp dN, #0.0
    if word & 0xffe0_7c1f == 0x1e60_2008 {
        let rn = (word >> 5) & 0x1f;
        *nzcv = fp_compare(fp[rn as usize], 0.0f64.to_bits());
        return Ok(Step::Next);
    }
    // fcmp dN, dM
    if word & 0xffe0_7c1f == 0x1e60_2000 {
        let rn = (word >> 5) & 0x1f;
        let rm = (word >> 16) & 0x1f;
        *nzcv = fp_compare(fp[rn as usize], fp[rm as usize]);
        return Ok(Step::Next);
    }
    // add/sub immediate
    if word & 0x1f00_0000 == 0x1100_0000 {
        let sf = word >> 31;
        let sub = word >> 30 & 1 == 1;
        let set_flags = word >> 29 & 1 == 1;
        let shift = word >> 22 & 1;
        let imm = (word >> 10) & 0xfff;
        let imm = if shift == 1 { imm << 12 } else { imm };
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let operand = read_reg(x, *sp, rn, !set_flags);
        let (result, flags) = if sub {
            add_with_carry(operand, !u64::from(imm), 1, sf == 1)
        } else {
            add_with_carry(operand, u64::from(imm), 0, sf == 1)
        };
        if set_flags {
            *nzcv = flags;
            if rd != 31 {
                write_reg(x, sp, rd, result, false);
            }
        } else {
            write_reg(x, sp, rd, result, true);
            if rd == 31 && result > linear_base {
                return Err(EmuError::StackTooLarge);
            }
        }
        return Ok(Step::Next);
    }
    // add/sub shifted register
    if word & 0x1f00_0000 == 0x0b00_0000 {
        let sf = word >> 31;
        let sub = word >> 30 & 1 == 1;
        let set_flags = word >> 29 & 1 == 1;
        let shift = (word >> 22) & 3;
        let rm = (word >> 16) & 0x1f;
        let amount = (word >> 10) & 0x3f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let rhs = shifted(read_reg(x, *sp, rm, false), shift, amount, sf == 1);
        let lhs = read_reg(x, *sp, rn, false);
        let (result, flags) = if sub {
            add_with_carry(lhs, !rhs, 1, sf == 1)
        } else {
            add_with_carry(lhs, rhs, 0, sf == 1)
        };
        if set_flags {
            *nzcv = flags;
            if rd != 31 {
                write_reg(x, sp, rd, result, false);
            }
        } else {
            write_reg(x, sp, rd, result, false);
        }
        return Ok(Step::Next);
    }
    // logical shifted register
    if word & 0x1f00_0000 == 0x0a00_0000 {
        let sf = word >> 31;
        let opc = (word >> 29) & 3;
        let shift = (word >> 22) & 3;
        let rm = (word >> 16) & 0x1f;
        let amount = (word >> 10) & 0x3f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let rhs = shifted(read_reg(x, *sp, rm, false), shift, amount, sf == 1);
        let lhs = read_reg(x, *sp, rn, false);
        let result = match opc {
            0 => lhs & rhs,
            1 => lhs | rhs,
            2 => lhs ^ rhs,
            3 => {
                let result = lhs & rhs;
                let mask = if sf == 1 {
                    u64::MAX
                } else {
                    u64::from(u32::MAX)
                };
                *nzcv = flags_for(result & mask, sf == 1);
                if rd != 31 {
                    write_reg(x, sp, rd, result, false);
                }
                return Ok(Step::Next);
            }
            _ => unreachable!(),
        };
        write_reg(x, sp, rd, result, false);
        return Ok(Step::Next);
    }
    // move wide
    if word & 0x1f80_0000 == 0x1280_0000 {
        let sf = word >> 31;
        let opc = (word >> 29) & 3;
        let hw = (word >> 21) & 3;
        let imm = u64::from((word >> 5) & 0xffff) << (hw * 16);
        let rd = word & 0x1f;
        let mask = if sf == 1 {
            u64::MAX
        } else {
            u64::from(u32::MAX)
        };
        let value = match opc {
            0 => (!imm) & mask,
            2 => imm & mask,
            3 => (read_reg(x, *sp, rd, false) & !(0xffffu64 << (hw * 16))) | imm,
            _ => return Err(EmuError::Unsupported { pc, word }),
        };
        write_reg(x, sp, rd, value, false);
        return Ok(Step::Next);
    }
    // data-processing 2-source
    if word & 0x1fe0_0000 == 0x1ac0_0000 {
        let sf = word >> 31;
        let rm = (word >> 16) & 0x1f;
        let opcode = (word >> 10) & 0x3f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let lhs = read_reg(x, *sp, rn, false);
        let rhs = read_reg(x, *sp, rm, false);
        let value = match opcode {
            0b000010 => {
                if rhs == 0 {
                    return Err(EmuError::DivisionByZero { pc });
                }
                if sf == 1 {
                    lhs / rhs
                } else {
                    u64::from((lhs as u32) / (rhs as u32))
                }
            }
            0b000011 => {
                if rhs == 0 {
                    return Err(EmuError::DivisionByZero { pc });
                }
                if sf == 1 {
                    (lhs as i64).wrapping_div(rhs as i64) as u64
                } else {
                    u64::from((lhs as i32).wrapping_div(rhs as i32) as u32)
                }
            }
            0b001000 => {
                if sf == 1 {
                    lhs.wrapping_shl(rhs as u32)
                } else {
                    u64::from((lhs as u32).wrapping_shl(rhs as u32 & 31))
                }
            }
            0b001001 => {
                if sf == 1 {
                    lhs.wrapping_shr(rhs as u32)
                } else {
                    u64::from((lhs as u32).wrapping_shr(rhs as u32 & 31))
                }
            }
            0b001010 => {
                if sf == 1 {
                    ((lhs as i64) >> (rhs as u32 & 63)) as u64
                } else {
                    u64::from(((lhs as i32) >> (rhs as u32 & 31)) as u32)
                }
            }
            _ => return Err(EmuError::Unsupported { pc, word }),
        };
        write_reg(x, sp, rd, value, false);
        return Ok(Step::Next);
    }
    // data-processing 3-source
    if word & 0x1f00_0000 == 0x1b00_0000 {
        let sf = word >> 31;
        let rm = (word >> 16) & 0x1f;
        let sub = word >> 15 & 1 == 1;
        let ra = (word >> 10) & 0x1f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let product = read_reg(x, *sp, rn, false).wrapping_mul(read_reg(x, *sp, rm, false));
        let accumulator = read_reg(x, *sp, ra, false);
        let value = if sub {
            accumulator.wrapping_sub(product)
        } else {
            accumulator.wrapping_add(product)
        };
        let value = if sf == 1 {
            value
        } else {
            u64::from(value as u32)
        };
        write_reg(x, sp, rd, value, false);
        return Ok(Step::Next);
    }
    // conditional select (csinc only)
    if word & 0x1fe0_0000 == 0x1a80_0000 {
        let sf = word >> 31;
        let rm = (word >> 16) & 0x1f;
        let cond = ((word >> 12) & 0xf) as u8;
        let op2 = (word >> 10) & 3;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        if op2 != 1 {
            return Err(EmuError::Unsupported { pc, word });
        }
        let value = if condition(*nzcv, cond) {
            read_reg(x, *sp, rn, false)
        } else {
            read_reg(x, *sp, rm, false).wrapping_add(1)
        };
        let value = if sf == 1 {
            value
        } else {
            u64::from(value as u32)
        };
        write_reg(x, sp, rd, value, false);
        return Ok(Step::Next);
    }
    // bitfield (the right-shift immediate form used by memory.size)
    if word & 0x1f00_0000 == 0x1300_0000 {
        let sf = word >> 31;
        let opc = (word >> 29) & 3;
        let immr = (word >> 16) & 0x3f;
        let imms = (word >> 10) & 0x3f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let bits = if sf == 1 { 64 } else { 32 };
        if imms != bits - 1 {
            return Err(EmuError::Unsupported { pc, word });
        }
        let value = read_reg(x, *sp, rn, false);
        let result = match opc {
            2 => value.wrapping_shr(immr),
            0 => {
                if sf == 1 {
                    ((value as i64) >> immr) as u64
                } else {
                    u64::from(((value as u32 as i32) >> immr) as u32)
                }
            }
            _ => return Err(EmuError::Unsupported { pc, word }),
        };
        write_reg(x, sp, rd, result, false);
        return Ok(Step::Next);
    }
    // FP load/store unsigned offset (V = 1)
    if word & 0x3b00_0000 == 0x3900_0000 && word & 0x0400_0000 != 0 {
        let size = (word >> 30) & 3;
        let opc = (word >> 22) & 3;
        if size != 3 {
            return Err(EmuError::Unsupported { pc, word });
        }
        let imm = (word >> 10) & 0xfff;
        let offset = u64::from(imm) << size;
        let rn = (word >> 5) & 0x1f;
        let rt = word & 0x1f;
        let base = read_reg(x, *sp, rn, true);
        let address = base.wrapping_add(offset);
        let bytes = 1u64 << size;
        let start = checked_access(pc, address, bytes, stack_bytes, linear_base, linear_len)?;
        let end = start + bytes as usize;
        match opc {
            0 => {
                let value = fp[rt as usize];
                for (index, byte) in memory[start..end].iter_mut().enumerate() {
                    *byte = (value >> (8 * index)) as u8;
                }
            }
            1 => {
                let mut value = 0u64;
                for (index, &byte) in memory[start..end].iter().enumerate() {
                    value |= u64::from(byte) << (8 * index);
                }
                fp[rt as usize] = value;
            }
            _ => return Err(EmuError::Unsupported { pc, word }),
        }
        return Ok(Step::Next);
    }
    // load/store unsigned offset
    if word & 0x3b00_0000 == 0x3900_0000 && word & 0x0400_0000 == 0 {
        let size = (word >> 30) & 3;
        let opc = (word >> 22) & 3;
        let imm = (word >> 10) & 0xfff;
        let offset = u64::from(imm) << size;
        let rn = (word >> 5) & 0x1f;
        let rt = word & 0x1f;
        let base = read_reg(x, *sp, rn, true);
        access(
            pc,
            base.wrapping_add(offset),
            size,
            opc,
            rt,
            x,
            sp,
            memory,
            stack_bytes,
            linear_base,
            linear_len,
        )?;
        return Ok(Step::Next);
    }
    // load/store unscaled
    if word & 0x3b00_0000 == 0x3800_0000 && word & 0x0400_0000 == 0 {
        let size = (word >> 30) & 3;
        let opc = (word >> 22) & 3;
        let imm = sign_extend((word >> 12) & 0x1ff, 9) as u64;
        let rn = (word >> 5) & 0x1f;
        let rt = word & 0x1f;
        let base = read_reg(x, *sp, rn, true);
        access(
            pc,
            base.wrapping_add(imm),
            size,
            opc,
            rt,
            x,
            sp,
            memory,
            stack_bytes,
            linear_base,
            linear_len,
        )?;
        return Ok(Step::Next);
    }
    Err(EmuError::Unsupported { pc, word })
}

#[allow(clippy::too_many_arguments)]
fn access(
    pc: usize,
    address: u64,
    size: u32,
    opc: u32,
    rt: u32,
    x: &mut [u64; 31],
    sp: &mut u64,
    memory: &mut [u8],
    stack_bytes: usize,
    linear_base: u64,
    linear_len: u64,
) -> Result<(), EmuError> {
    let bytes = 1u64 << size;
    let start = checked_access(pc, address, bytes, stack_bytes, linear_base, linear_len)?;
    let end = start + bytes as usize;
    match opc {
        0 => {
            let value = read_reg(x, *sp, rt, false);
            for (index, byte) in memory[start..end].iter_mut().enumerate() {
                *byte = (value >> (8 * index)) as u8;
            }
        }
        1..=3 => {
            let mut raw = 0u64;
            for (index, &byte) in memory[start..end].iter().enumerate() {
                raw |= u64::from(byte) << (8 * index);
            }
            let value = match opc {
                1 => raw,
                2 => match size {
                    0 => u64::from(raw as u8 as i8 as i32 as u32),
                    1 => u64::from(raw as u16 as i16 as i32 as u32),
                    2 => raw as u32 as i32 as i64 as u64,
                    _ => return Err(EmuError::Unsupported { pc, word: opc }),
                },
                _ => match size {
                    0 => raw as u8 as i8 as i64 as u64,
                    1 => raw as u16 as i16 as i64 as u64,
                    _ => return Err(EmuError::Unsupported { pc, word: opc }),
                },
            };
            write_reg(x, sp, rt, value, false);
        }
        _ => {
            return Err(EmuError::Unsupported { pc, word: opc });
        }
    }
    Ok(())
}

fn checked_access(
    pc: usize,
    address: u64,
    bytes: u64,
    stack_bytes: usize,
    linear_base: u64,
    linear_len: u64,
) -> Result<usize, EmuError> {
    let linear_end = linear_base.saturating_add(linear_len);
    let valid = if address >= linear_base {
        address
            .checked_add(bytes)
            .is_some_and(|end| end <= linear_end)
    } else {
        address
            .checked_add(bytes)
            .is_some_and(|end| end <= stack_bytes as u64)
    };
    if !valid {
        return Err(EmuError::OutOfBounds {
            pc,
            address,
            size: bytes,
        });
    }
    Ok(address as usize)
}

fn fp_compare(lhs_bits: u64, rhs_bits: u64) -> u8 {
    let lhs = f64::from_bits(lhs_bits);
    let rhs = f64::from_bits(rhs_bits);
    if lhs.is_nan() || rhs.is_nan() {
        // N=0, Z=0, C=1, V=1 (unordered).
        return 0b0011;
    }
    if lhs < rhs {
        0b1000 // N=1, Z=0, C=0, V=0.
    } else if lhs == rhs {
        0b0110 // N=0, Z=1, C=1, V=0.
    } else {
        0b0010 // N=0, Z=0, C=1, V=0.
    }
}

fn read_reg(x: &[u64; 31], sp: u64, code: u32, allow_sp: bool) -> u64 {
    if code == 31 {
        if allow_sp { sp } else { 0 }
    } else {
        x[code as usize]
    }
}

fn write_reg(x: &mut [u64; 31], sp: &mut u64, code: u32, value: u64, allow_sp: bool) {
    if code == 31 {
        if allow_sp {
            *sp = value;
        }
    } else {
        x[code as usize] = value;
    }
}

fn shifted(value: u64, shift: u32, amount: u32, is64: bool) -> u64 {
    let amount = if is64 { amount & 63 } else { amount & 31 };
    match shift {
        0 => value.wrapping_shl(amount),
        1 => value.wrapping_shr(amount),
        2 => {
            if is64 {
                ((value as i64) >> amount) as u64
            } else {
                u64::from(((value as u32 as i32) >> amount) as u32)
            }
        }
        _ => value.rotate_right(amount),
    }
}

fn add_with_carry(lhs: u64, rhs: u64, carry: u64, is64: bool) -> (u64, u8) {
    if is64 {
        let (sum, c1) = lhs.overflowing_add(rhs);
        let (sum, c2) = sum.overflowing_add(carry);
        let carry_out = c1 || c2;
        let overflow = ((lhs ^ sum) & (rhs ^ sum) & (1 << 63)) != 0;
        (sum, flags(sum, carry_out, overflow, true))
    } else {
        let lhs = lhs as u32;
        let rhs = rhs as u32;
        let (sum, c1) = lhs.overflowing_add(rhs);
        let (sum, c2) = sum.overflowing_add(carry as u32);
        let carry_out = c1 || c2;
        let overflow = ((lhs ^ sum) & (rhs ^ sum) & (1 << 31)) != 0;
        (
            u64::from(sum),
            flags(u64::from(sum), carry_out, overflow, false),
        )
    }
}

fn flags(result: u64, carry: bool, overflow: bool, is64: bool) -> u8 {
    let sign = if is64 {
        result >> 63
    } else {
        (result >> 31) & 1
    };
    let zero = if is64 {
        result == 0
    } else {
        result as u32 == 0
    };
    (u8::from(sign != 0) << 3) | (u8::from(zero) << 2) | (u8::from(carry) << 1) | u8::from(overflow)
}

fn flags_for(result: u64, is64: bool) -> u8 {
    flags(result, false, false, is64)
}

fn condition(nzcv: u8, cond: u8) -> bool {
    let n = nzcv & 8 != 0;
    let z = nzcv & 4 != 0;
    let c = nzcv & 2 != 0;
    let v = nzcv & 1 != 0;
    match cond {
        0 => z,
        1 => !z,
        2 => c,
        3 => !c,
        4 => n,
        5 => !n,
        6 => v,
        7 => !v,
        8 => c && !z,
        9 => !c || z,
        10 => n == v,
        11 => n != v,
        12 => !z && n == v,
        13 => z || n != v,
        14 => true,
        _ => false,
    }
}

fn sign_extend(value: u32, bits: u32) -> i64 {
    let shift = 64 - bits;
    (((value as u64) << shift) as i64) >> shift
}
