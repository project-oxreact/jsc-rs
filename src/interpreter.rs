// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
/*
 * Copyright (C) 2011-2021 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
//! Scalar instruction execution for the pinned JavaScriptCore bytecode format.
//! Arithmetic follows runtime/CommonSlowPaths.cpp. No cells, profiling,
//! exception handlers or object coercions cross this boundary. Calls suspend
//! the current frame and resume it after the result reaches its destination.

mod stack;
pub(crate) use stack::{Block, Callee, FIRST_ARGUMENT, Handler, execute_script};

use crate::bytecode::{self, DecodeError, FIRST_CONSTANT_REGISTER, Value};
use crate::numeric::{to_int32, to_uint32};
use crate::values::ValueBits as Word;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Decode(DecodeError),
    BadRegister(i32),
    InvalidValue(u64),
    Unsupported { offset: usize, opcode: &'static str },
    BudgetExceeded(usize),
    StackOverflow,
    Thrown { offset: usize, value: Word },
    MissingReturn,
}

impl From<DecodeError> for Error {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

/// Registers -1, -2, ... refer to consecutive locals. Nonnegative register
/// offsets index the caller-provided frame verbatim, including its header.
/// Constants are read-only. Out-of-line offsets are relative to the opcode.
pub struct Frame<'a> {
    pub locals: &'a mut [Word],
    pub arguments: &'a [Word],
    pub constants: &'a [Word],
    pub jumps: &'a std::collections::BTreeMap<usize, i32>,
}

enum Exit {
    Return(Word),
    Call {
        offset: usize,
        resume: usize,
        dst: i32,
        callee: i32,
        args: Vec<Word>,
    },
}

pub(crate) fn number(value: Word) -> f64 {
    if value.is_null() {
        0.0
    } else if let Some(flag) = value.as_bool() {
        u8::from(flag) as f64
    } else {
        value.as_number().unwrap_or(f64::NAN)
    }
}

fn truthy(value: Word) -> bool {
    let n = number(value);
    n != 0.0 && !n.is_nan()
}

fn equal(a: Word, b: Word, strict: bool) -> bool {
    if a.is_undefined_or_null() || b.is_undefined_or_null() {
        return a == b || (!strict && a.is_undefined_or_null() && b.is_undefined_or_null());
    }
    (!strict || a.is_boolean() == b.is_boolean()) && number(a) == number(b)
}

fn compare(op: &str, a: Word, b: Word) -> Option<bool> {
    let (x, y) = (number(a), number(b));
    Some(match op {
        "eq" => equal(a, b, false),
        "neq" => !equal(a, b, false),
        "stricteq" => equal(a, b, true),
        "nstricteq" => !equal(a, b, true),
        "less" => x < y,
        "lesseq" => x <= y,
        "greater" => x > y,
        "greatereq" => x >= y,
        "nless" => x >= y || x.is_nan() || y.is_nan(),
        "nlesseq" => x > y || x.is_nan() || y.is_nan(),
        "ngreater" => x <= y || x.is_nan() || y.is_nan(),
        "ngreatereq" => x < y || x.is_nan() || y.is_nan(),
        "below" => a.get_u32()? < b.get_u32()?,
        "beloweq" => a.get_u32()? <= b.get_u32()?,
        _ => return None,
    })
}

fn binary(op: &str, a: Word, b: Word) -> Option<Word> {
    if let Some(result) = compare(op, a, b) {
        return Some(Word::from_bool(result));
    }
    let (x, y) = (number(a), number(b));
    let value = match op {
        "add" => x + y,
        "sub" => x - y,
        "mul" => x * y,
        "pow" => crate::numeric::pow(x, y),
        "div" => x / y,
        "mod" => x % y,
        "bitand" => (to_int32(x) & to_int32(y)) as f64,
        "bitor" => (to_int32(x) | to_int32(y)) as f64,
        "bitxor" => (to_int32(x) ^ to_int32(y)) as f64,
        "lshift" => to_int32(x).wrapping_shl(to_uint32(y)) as f64,
        "rshift" => to_int32(x).wrapping_shr(to_uint32(y)) as f64,
        // JSC follows this operation with op_unsigned when the result
        // needs to be exposed as a positive number.
        "urshift" => to_uint32(x).wrapping_shr(to_uint32(y)) as i32 as f64,
        _ => return None,
    };
    Some(Word::from_number_purified(value))
}

impl Frame<'_> {
    fn read(&self, reg: i32) -> Result<Word, Error> {
        let value = match reg {
            ..0 => self.locals.get((!reg) as usize),
            FIRST_CONSTANT_REGISTER.. => {
                self.constants.get((reg - FIRST_CONSTANT_REGISTER) as usize)
            }
            _ => self.arguments.get(reg as usize),
        }
        .copied()
        .ok_or(Error::BadRegister(reg))?;
        if value.is_well_formed()
            && (value.is_number() || value.is_boolean() || value.is_undefined_or_null())
        {
            Ok(value)
        } else {
            Err(Error::InvalidValue(value.raw()))
        }
    }

    fn write(&mut self, reg: i32, value: Word) -> Result<(), Error> {
        if reg >= 0 {
            return Err(Error::BadRegister(reg));
        }
        *self
            .locals
            .get_mut((!reg) as usize)
            .ok_or(Error::BadRegister(reg))? = value;
        Ok(())
    }

    /// Execute a single scalar function. Validate all branch destinations
    /// before mutating the frame. An execution error can leave partial writes.
    pub fn execute(&mut self, stream: &[u8], mut budget: usize) -> Result<Word, Error> {
        bytecode::validate_branches(stream, |at| self.jumps.get(&at).copied())?;
        match self.resume(stream, 0, &mut budget)? {
            Exit::Return(value) => Ok(value),
            Exit::Call { offset, .. } => Err(Error::Unsupported {
                offset,
                opcode: "op_call",
            }),
        }
    }

    // Compiler-owned streams were validated once by Emitter::finish.
    fn resume(&mut self, stream: &[u8], mut pc: usize, budget: &mut usize) -> Result<Exit, Error> {
        let jumps = self.jumps;
        let lookup = |at| jumps.get(&at).copied();
        while *budget != 0 {
            *budget -= 1;
            if pc == stream.len() {
                return Err(Error::MissingReturn);
            }
            let inst = bytecode::decode_at(stream, pc)?;
            let opcode = inst.opcode().name;
            let unsupported = Error::Unsupported { offset: pc, opcode };
            let op = opcode
                .strip_prefix("op_")
                .ok_or_else(|| unsupported.clone())?;
            let reg = |i| match inst.operands().nth(i).map(|slot| slot.value) {
                Some(Value::Register(id)) => Ok(id),
                _ => Err(unsupported.clone()),
            };
            let read = |i| self.read(reg(i)?);
            pc = inst.next_offset();
            match op {
                "throw" => {
                    return Err(Error::Thrown {
                        offset: inst.offset(),
                        value: read(0)?,
                    });
                }
                "ret" => return read(0).map(Exit::Return),
                "call" => {
                    let dst = reg(0)?;
                    let callee = reg(1)?;
                    let count = inst.operands().nth(2).unwrap().raw as usize;
                    let offset = inst.operands().nth(3).unwrap().raw as usize;
                    // CallFrame::headerSizeInRegisters is five on JSVALUE64.
                    // The first slot is this. Arguments grow toward register 0.
                    let end = offset
                        .checked_sub(FIRST_ARGUMENT)
                        .ok_or_else(|| unsupported.clone())?;
                    if count == 0 || end >= self.locals.len() || count - 1 > end {
                        return Err(unsupported);
                    }
                    let mut args = Vec::with_capacity(count - 1);
                    for slot in (end - (count - 1)..end).rev() {
                        args.push(self.read(!(slot as i32))?);
                    }
                    return Ok(Exit::Call {
                        offset: inst.offset(),
                        resume: pc,
                        dst,
                        callee,
                        args,
                    });
                }
                "nop" => {}
                "enter" => self.locals.fill(Word::UNDEFINED),
                "inc" | "dec" => {
                    let n = number(read(0)?);
                    self.write(
                        reg(0)?,
                        Word::from_number_purified(if op == "inc" { n + 1.0 } else { n - 1.0 }),
                    )?;
                }
                _ if op.starts_with('j') => {
                    let take = match op {
                        "jmp" => true,
                        "jtrue" => truthy(read(0)?),
                        "jfalse" => !truthy(read(0)?),
                        "jeq_null" | "jundefined_or_null" => read(0)?.is_undefined_or_null(),
                        "jneq_null" | "jnundefined_or_null" => !read(0)?.is_undefined_or_null(),
                        _ => compare(&op[1..], read(0)?, read(1)?)
                            .ok_or_else(|| unsupported.clone())?,
                    };
                    if take {
                        pc = inst.branch_target(lookup)?.ok_or(unsupported)?;
                    }
                }
                _ => {
                    let dst = reg(0)?;
                    let a = read(1)?;
                    let value = match op {
                        "mov" => a,
                        "negate" => Word::from_number_purified(-number(a)),
                        "not" => Word::from_bool(!truthy(a)),
                        "bitnot" => Word::from_i32(!to_int32(number(a))),
                        "to_number" | "to_numeric" => Word::from_number_purified(number(a)),
                        "unsigned" => Word::from_u32(to_uint32(number(a))),
                        "eq_null" | "is_undefined_or_null" => {
                            Word::from_bool(a.is_undefined_or_null())
                        }
                        "neq_null" => Word::from_bool(!a.is_undefined_or_null()),
                        "is_boolean" => Word::from_bool(a.is_boolean()),
                        "is_number" => Word::from_bool(a.is_number()),
                        _ => binary(op, a, read(2)?).ok_or(unsupported)?,
                    };
                    self.write(dst, value)?;
                }
            }
        }
        Err(Error::BudgetExceeded(pc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(code: &[u8], constants: &[Word]) -> Result<Word, Error> {
        Frame {
            locals: &mut [Word::EMPTY; 2],
            arguments: &[],
            constants,
            jumps: &Default::default(),
        }
        .execute(code, 100)
    }
    #[test]
    fn count_and_branch() {
        // r0 = 0; do { r0++ } while (r0 < 10); return r0
        let stream = [135, 147, 255, 16, 183, 255, 0, 84, 255, 17, 253, 107, 255];
        assert_eq!(
            run(&stream, &[Word::from_i32(0), Word::from_i32(10)]),
            Ok(Word::from_i32(10))
        );
    }
    #[test]
    fn arithmetic_and_coercion() {
        let sum = [161, 255, 16, 17, 0, 0, 107, 255];
        assert_eq!(run(&sum, &[Word::TRUE, Word::NULL]), Ok(Word::from_i32(1)));
        assert_eq!(
            run(&sum, &[Word::from_i32(i32::MAX), Word::TRUE])
                .unwrap()
                .as_number(),
            Some(2147483648.)
        );
        let shift = [160, 255, 16, 17, 194, 254, 255, 0, 107, 254];
        assert_eq!(
            run(&shift, &[Word::from_i32(-1), Word::from_i32(32)])
                .unwrap()
                .get_u32(),
            Some(u32::MAX)
        );
        assert_eq!(
            run(&[185, 255, 16, 0, 0, 107, 255], &[Word::NULL])
                .unwrap()
                .as_number()
                .unwrap()
                .to_bits(),
            (-0.0f64).to_bits()
        );
    }
    #[test]
    fn reject_invalid_frames_and_loops() {
        assert_eq!(
            run(&[107, 16], &[]),
            Err(Error::BadRegister(FIRST_CONSTANT_REGISTER))
        );
        assert!(matches!(
            run(&[107, 16], &[Word::EMPTY]),
            Err(Error::InvalidValue(_))
        ));
        assert!(matches!(
            run(&[72, 1, 107, 255], &[]),
            Err(Error::Decode(_))
        ));
        assert_eq!(run(&[130, 72, 255], &[]), Err(Error::BudgetExceeded(0)));
    }
}
