// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/wasm/WasmFunctionParser.h (the instruction subset and
// trap conditions) and assembler/ARM64Assembler.h (through
// `src/wasm_arm64/encoder.rs`). Complete upstream notices are retained there
// and in `src/baseline/WEBKIT-LICENSES`.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).

//! Checked lowering of a validated Wasm function to AArch64 words.
//!
//! This is a small direct backend. It decodes a bounded, validated subset —
//! i32/i64 constants, locals, wrapping arithmetic, bitwise/shift, comparisons,
//! division/remainder with zero traps, `drop`, `return` and `unreachable` — and
//! emits AArch64 through [`super::encoder`] with a [`super::frame`] layout and a
//! simple register allocator that spills the oldest live operand to its stack
//! slot. It does not allocate executable memory or run native code.
//!
//! Control flow, memory accesses and floating point are deliberately outside
//! this milestone; they are reported as [`LowerError::Unsupported`] rather than
//! mis-lowered.

use core::fmt;

use super::encoder::{
    AArch64Encoder, Condition, DataSize, EncodeError, Gpr, LogicalOp, Shift, madd_msub_word,
};
use super::frame::{
    ALLOCATABLE, FrameLayout, RETURN, SCRATCH0, SCRATCH1, emit_epilogue, emit_prologue, load_slot,
    store_slot,
};
use crate::wasm::Reader;
use crate::wasm_module::{Module, ValType};

/// The largest number of locals this bounded backend accepts.
pub const MAX_LOCALS: usize = 1024;

/// Why a validated function could not be lowered by this backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LowerError {
    /// The function uses an instruction or type outside this bounded subset.
    Unsupported(&'static str),
    /// The body did not decode consistently (a validator bug or a stale body).
    Invalid(&'static str),
    /// An AArch64 word could not be encoded.
    Encode(EncodeError),
}

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LowerError::Unsupported(what) => {
                write!(f, "unsupported by the ARM64 Wasm backend: {what}")
            }
            LowerError::Invalid(what) => write!(f, "invalid Wasm body: {what}"),
            LowerError::Encode(error) => write!(f, "AArch64 encoding failed: {error}"),
        }
    }
}

impl std::error::Error for LowerError {}

impl From<EncodeError> for LowerError {
    fn from(error: EncodeError) -> Self {
        LowerError::Encode(error)
    }
}

/// A trap the lowered code can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    /// `unreachable`.
    Unreachable,
    /// Integer division or remainder by zero.
    IntegerDivideByZero,
    /// Signed division of the minimum value by -1.
    IntegerOverflow,
}

/// One emitted trap site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapSite {
    /// Byte offset of the trap instruction in [`LoweredFunction::bytes`].
    pub offset: usize,
    /// Offset of the Wasm instruction that can trap, in the function body.
    pub wasm_offset: usize,
    /// What the trap means.
    pub kind: TrapKind,
}

/// The operation of one decoded instruction. The subset is intentionally
/// small; unsupported opcodes never produce an [`Instr`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    I32Const(i32),
    I64Const(i64),
    I32Add,
    I32Sub,
    I32Mul,
    I32DivS,
    I32DivU,
    I32RemS,
    I32RemU,
    I32And,
    I32Or,
    I32Xor,
    I32Shl,
    I32ShrS,
    I32ShrU,
    I32Eqz,
    I32Eq,
    I32Ne,
    I32LtS,
    I32LtU,
    I32GtS,
    I32GtU,
    I32LeS,
    I32LeU,
    I32GeS,
    I32GeU,
    I64Add,
    I64Sub,
    I64Mul,
    I64DivS,
    I64DivU,
    I64RemS,
    I64RemU,
    I64And,
    I64Or,
    I64Xor,
    I64Shl,
    I64ShrS,
    I64ShrU,
    I64Eqz,
    I64Eq,
    I64Ne,
    I64LtS,
    I64LtU,
    I64GtS,
    I64GtU,
    I64LeS,
    I64LeU,
    I64GeS,
    I64GeU,
    Drop,
    Unreachable,
    Return,
}

impl Op {
    /// The value type this instruction produces, or `None` for a void op.
    #[must_use]
    pub const fn result(self) -> Option<ValType> {
        match self {
            Op::LocalGet(_) => None, // replaced by the decoded local type
            Op::I32Const(_)
            | Op::I32Add
            | Op::I32Sub
            | Op::I32Mul
            | Op::I32DivS
            | Op::I32DivU
            | Op::I32RemS
            | Op::I32RemU
            | Op::I32And
            | Op::I32Or
            | Op::I32Xor
            | Op::I32Shl
            | Op::I32ShrS
            | Op::I32ShrU => Some(ValType::I32),
            Op::I64Const(_)
            | Op::I64Add
            | Op::I64Sub
            | Op::I64Mul
            | Op::I64DivS
            | Op::I64DivU
            | Op::I64RemS
            | Op::I64RemU
            | Op::I64And
            | Op::I64Or
            | Op::I64Xor
            | Op::I64Shl
            | Op::I64ShrS
            | Op::I64ShrU => Some(ValType::I64),
            Op::I32Eqz
            | Op::I32Eq
            | Op::I32Ne
            | Op::I32LtS
            | Op::I32LtU
            | Op::I32GtS
            | Op::I32GtU
            | Op::I32LeS
            | Op::I32LeU
            | Op::I32GeS
            | Op::I32GeU
            | Op::I64Eqz
            | Op::I64Eq
            | Op::I64Ne
            | Op::I64LtS
            | Op::I64LtU
            | Op::I64GtS
            | Op::I64GtU
            | Op::I64LeS
            | Op::I64LeU
            | Op::I64GeS
            | Op::I64GeU => Some(ValType::I32),
            Op::LocalSet(_) | Op::LocalTee(_) | Op::Drop | Op::Unreachable | Op::Return => None,
        }
    }
}

/// One decoded instruction with its body offset and, when it produces a value,
/// that value's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instr {
    pub op: Op,
    /// Type produced by the instruction, or `None`.
    pub result: Option<ValType>,
    /// Offset of the opcode in the function body.
    pub wasm_offset: usize,
}

/// A lowered function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweredFunction {
    /// Little-endian AArch64 code.
    pub bytes: Vec<u8>,
    /// Frame the code was emitted for.
    pub layout: FrameLayout,
    /// Decoded instructions, for the reference evaluator and tests.
    pub instructions: Vec<Instr>,
    /// Emitted trap sites.
    pub traps: Vec<TrapSite>,
    /// Highest operand-stack depth seen.
    pub max_stack: u32,
}

/// Lowers function `index` (among the module's own functions) of an already
/// parsed and validated module. `bytes` must be the input `module` came from.
pub fn lower_function(
    module: &Module<'_>,
    bytes: &[u8],
    index: usize,
) -> Result<LoweredFunction, LowerError> {
    let body = module
        .function_bodies
        .get(index)
        .and_then(|range| bytes.get(range.clone()))
        .ok_or(LowerError::Invalid("function body is outside the module"))?;
    let function_type = module
        .function_types
        .get(module.imported_function_count + index)
        .and_then(|&ty| module.type_signatures.get(ty as usize))
        .ok_or(LowerError::Invalid("function has no signature"))?;
    let params = &function_type.params;
    let results = &function_type.results;
    if results.len() > 1 {
        return Err(LowerError::Unsupported("multiple results"));
    }
    let mut locals = Vec::with_capacity(params.len());
    for &param in params {
        locals.push(lowerable(param)?);
    }
    let result = results.first().copied().map(lowerable).transpose()?;

    let mut reader = Reader::new(body);
    let groups = reader
        .parse_var_uint32()
        .ok_or(LowerError::Invalid("local groups count"))?;
    for _ in 0..groups {
        let count = reader
            .parse_var_uint32()
            .ok_or(LowerError::Invalid("local count"))?;
        let ty = local_type(&mut reader)?;
        let total = locals.len() as u64 + u64::from(count);
        if total > MAX_LOCALS as u64 {
            return Err(LowerError::Unsupported("too many locals"));
        }
        locals.extend(std::iter::repeat_n(ty, count as usize));
    }

    let (instructions, max_stack) = decode(&mut reader, &locals, result)?;
    let layout = FrameLayout::new(locals.len() as u32, max_stack);
    let mut enc = AArch64Encoder::new();
    emit_prologue(&mut enc, &layout)?;
    if params.len() > 6 {
        return Err(LowerError::Unsupported("more than six parameters"));
    }
    for (index, &param) in params.iter().enumerate() {
        let slot = layout.local_offset(index as u32);
        let reg =
            Gpr::new(2 + index as u8).ok_or(LowerError::Unsupported("more than six parameters"))?;
        store_slot(&mut enc, &layout, slot, reg)?;
        let _ = param;
    }
    let mut emitter = Emitter {
        enc,
        layout,
        values: Vec::new(),
        free: ALLOCATABLE.iter().rev().copied().collect(),
        traps: Vec::new(),
        returned: false,
    };
    for instr in &instructions {
        emitter.emit(instr)?;
    }
    if !emitter.returned {
        emitter.finish(result)?;
    }
    emitter
        .enc
        .resolve_labels()
        .map_err(|_| LowerError::Invalid("branch labels"))?;
    Ok(LoweredFunction {
        bytes: emitter.enc.into_bytes(),
        layout,
        instructions,
        traps: emitter.traps,
        max_stack,
    })
}

fn lowerable(value: ValType) -> Result<ValType, LowerError> {
    match value {
        ValType::I32 | ValType::I64 => Ok(value),
        _ => Err(LowerError::Unsupported("non-integer value type")),
    }
}

fn local_type(reader: &mut Reader<'_>) -> Result<ValType, LowerError> {
    let byte = reader
        .parse_int7()
        .ok_or(LowerError::Invalid("local type"))?;
    match byte {
        -1 => Ok(ValType::I32),
        -2 => Ok(ValType::I64),
        _ => Err(LowerError::Unsupported("non-integer local")),
    }
}

fn decode(
    reader: &mut Reader<'_>,
    locals: &[ValType],
    result: Option<ValType>,
) -> Result<(Vec<Instr>, u32), LowerError> {
    let mut stack: Vec<ValType> = Vec::new();
    let mut instructions = Vec::new();
    let mut max_stack = 0u32;
    let mut reachable = true;
    loop {
        let offset = reader.offset();
        let opcode = reader
            .parse_uint8()
            .ok_or(LowerError::Invalid("missing end"))?;
        if opcode == 0x0b {
            break;
        }
        if !reachable {
            skip_unreachable(reader, opcode)?;
            continue;
        }
        let instr = match opcode {
            0x00 => {
                reachable = false;
                stack.clear();
                Instr {
                    op: Op::Unreachable,
                    result: None,
                    wasm_offset: offset,
                }
            }
            0x01 => continue,
            0x0f => {
                if let Some(expected) = result {
                    pop(&mut stack, expected)?;
                }
                if !stack.is_empty() {
                    return Err(LowerError::Invalid("return with extra values"));
                }
                reachable = false;
                Instr {
                    op: Op::Return,
                    result: None,
                    wasm_offset: offset,
                }
            }
            0x1a => {
                stack.pop().ok_or(LowerError::Invalid("drop underflow"))?;
                Instr {
                    op: Op::Drop,
                    result: None,
                    wasm_offset: offset,
                }
            }
            0x20 | 0x21 | 0x22 => {
                let index = reader
                    .parse_var_uint32()
                    .ok_or(LowerError::Invalid("local index"))?;
                let ty = *locals
                    .get(index as usize)
                    .ok_or(LowerError::Invalid("local index out of range"))?;
                let op = match opcode {
                    0x20 => {
                        stack.push(ty);
                        Op::LocalGet(index)
                    }
                    0x21 => {
                        pop(&mut stack, ty)?;
                        Op::LocalSet(index)
                    }
                    _ => {
                        pop(&mut stack, ty)?;
                        stack.push(ty);
                        Op::LocalTee(index)
                    }
                };
                Instr {
                    op,
                    result: (opcode == 0x20).then_some(ty),
                    wasm_offset: offset,
                }
            }
            0x41 => {
                let value = reader
                    .parse_var_int32()
                    .ok_or(LowerError::Invalid("i32.const"))?;
                stack.push(ValType::I32);
                Instr {
                    op: Op::I32Const(value),
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            0x42 => {
                let value = reader
                    .parse_var_int64()
                    .ok_or(LowerError::Invalid("i64.const"))?;
                stack.push(ValType::I64);
                Instr {
                    op: Op::I64Const(value),
                    result: Some(ValType::I64),
                    wasm_offset: offset,
                }
            }
            opcode => decode_numeric(opcode, &mut stack, offset)?,
        };
        max_stack = max_stack.max(stack.len() as u32);
        instructions.push(instr);
    }
    if reachable {
        if let Some(expected) = result {
            pop(&mut stack, expected)?;
        }
        if !stack.is_empty() {
            return Err(LowerError::Invalid("extra values at function end"));
        }
    }
    Ok((instructions, max_stack))
}

fn skip_unreachable(reader: &mut Reader<'_>, opcode: u8) -> Result<(), LowerError> {
    match opcode {
        0x00 | 0x01 | 0x0f | 0x1a => Ok(()),
        0x20..=0x22 => {
            let _ = reader.parse_var_uint32();
            Ok(())
        }
        0x41 => {
            let _ = reader.parse_var_int32();
            Ok(())
        }
        0x42 => {
            let _ = reader.parse_var_int64();
            Ok(())
        }
        opcode if numeric_opcode(opcode) => Ok(()),
        _ => Err(LowerError::Unsupported("instruction after unreachable")),
    }
}

fn numeric_opcode(opcode: u8) -> bool {
    (0x45..=0x8a).contains(&opcode)
}

fn decode_numeric(
    opcode: u8,
    stack: &mut Vec<ValType>,
    offset: usize,
) -> Result<Instr, LowerError> {
    use Op::*;
    let (op, operand, result) = match opcode {
        0x45 => (I32Eqz, Some(ValType::I32), Some(ValType::I32)),
        0x46 => (I32Eq, Some(ValType::I32), Some(ValType::I32)),
        0x47 => (I32Ne, Some(ValType::I32), Some(ValType::I32)),
        0x48 => (I32LtS, Some(ValType::I32), Some(ValType::I32)),
        0x49 => (I32LtU, Some(ValType::I32), Some(ValType::I32)),
        0x4a => (I32GtS, Some(ValType::I32), Some(ValType::I32)),
        0x4b => (I32GtU, Some(ValType::I32), Some(ValType::I32)),
        0x4c => (I32LeS, Some(ValType::I32), Some(ValType::I32)),
        0x4d => (I32LeU, Some(ValType::I32), Some(ValType::I32)),
        0x4e => (I32GeS, Some(ValType::I32), Some(ValType::I32)),
        0x4f => (I32GeU, Some(ValType::I32), Some(ValType::I32)),
        0x50 => (I64Eqz, Some(ValType::I64), Some(ValType::I32)),
        0x51 => (I64Eq, Some(ValType::I64), Some(ValType::I32)),
        0x52 => (I64Ne, Some(ValType::I64), Some(ValType::I32)),
        0x53 => (I64LtS, Some(ValType::I64), Some(ValType::I32)),
        0x54 => (I64LtU, Some(ValType::I64), Some(ValType::I32)),
        0x55 => (I64GtS, Some(ValType::I64), Some(ValType::I32)),
        0x56 => (I64GtU, Some(ValType::I64), Some(ValType::I32)),
        0x57 => (I64LeS, Some(ValType::I64), Some(ValType::I32)),
        0x58 => (I64LeU, Some(ValType::I64), Some(ValType::I32)),
        0x59 => (I64GeS, Some(ValType::I64), Some(ValType::I32)),
        0x5a => (I64GeU, Some(ValType::I64), Some(ValType::I32)),
        0x6a => (I32Add, Some(ValType::I32), Some(ValType::I32)),
        0x6b => (I32Sub, Some(ValType::I32), Some(ValType::I32)),
        0x6c => (I32Mul, Some(ValType::I32), Some(ValType::I32)),
        0x6d => (I32DivS, Some(ValType::I32), Some(ValType::I32)),
        0x6e => (I32DivU, Some(ValType::I32), Some(ValType::I32)),
        0x6f => (I32RemS, Some(ValType::I32), Some(ValType::I32)),
        0x70 => (I32RemU, Some(ValType::I32), Some(ValType::I32)),
        0x71 => (I32And, Some(ValType::I32), Some(ValType::I32)),
        0x72 => (I32Or, Some(ValType::I32), Some(ValType::I32)),
        0x73 => (I32Xor, Some(ValType::I32), Some(ValType::I32)),
        0x74 => (I32Shl, Some(ValType::I32), Some(ValType::I32)),
        0x75 => (I32ShrS, Some(ValType::I32), Some(ValType::I32)),
        0x76 => (I32ShrU, Some(ValType::I32), Some(ValType::I32)),
        0x7c => (I64Add, Some(ValType::I64), Some(ValType::I64)),
        0x7d => (I64Sub, Some(ValType::I64), Some(ValType::I64)),
        0x7e => (I64Mul, Some(ValType::I64), Some(ValType::I64)),
        0x7f => (I64DivS, Some(ValType::I64), Some(ValType::I64)),
        0x80 => (I64DivU, Some(ValType::I64), Some(ValType::I64)),
        0x81 => (I64RemS, Some(ValType::I64), Some(ValType::I64)),
        0x82 => (I64RemU, Some(ValType::I64), Some(ValType::I64)),
        0x83 => (I64And, Some(ValType::I64), Some(ValType::I64)),
        0x84 => (I64Or, Some(ValType::I64), Some(ValType::I64)),
        0x85 => (I64Xor, Some(ValType::I64), Some(ValType::I64)),
        0x86 => (I64Shl, Some(ValType::I64), Some(ValType::I64)),
        0x87 => (I64ShrS, Some(ValType::I64), Some(ValType::I64)),
        0x88 => (I64ShrU, Some(ValType::I64), Some(ValType::I64)),
        _ => return Err(LowerError::Unsupported("numeric opcode")),
    };
    let unary = matches!(op, I32Eqz | I64Eqz);
    if unary {
        pop(stack, operand.unwrap())?;
    } else {
        pop(stack, operand.unwrap())?;
        pop(stack, operand.unwrap())?;
    }
    stack.push(result.unwrap());
    Ok(Instr {
        op,
        result,
        wasm_offset: offset,
    })
}

fn pop(stack: &mut Vec<ValType>, expected: ValType) -> Result<(), LowerError> {
    match stack.pop() {
        Some(actual) if actual == expected => Ok(()),
        Some(_) => Err(LowerError::Invalid("operand type mismatch")),
        None => Err(LowerError::Invalid("operand stack underflow")),
    }
}

#[derive(Clone, Copy, Debug)]
enum Location {
    Reg(Gpr),
    Slot(u32),
}

#[derive(Clone, Copy, Debug)]
struct Value {
    ty: ValType,
    loc: Location,
}

struct Emitter {
    enc: AArch64Encoder,
    layout: FrameLayout,
    values: Vec<Value>,
    free: Vec<Gpr>,
    traps: Vec<TrapSite>,
    returned: bool,
}

impl Emitter {
    fn size(ty: ValType) -> DataSize {
        match ty {
            ValType::I64 => DataSize::X,
            _ => DataSize::W,
        }
    }

    fn alloc(&mut self) -> Result<Gpr, LowerError> {
        if let Some(reg) = self.free.pop() {
            return Ok(reg);
        }
        let Some(position) = self
            .values
            .iter()
            .position(|value| matches!(value.loc, Location::Reg(_)))
        else {
            return Err(LowerError::Invalid("no register to spill"));
        };
        let Location::Reg(reg) = self.values[position].loc else {
            unreachable!()
        };
        let slot = self.layout.stack_offset(position as u32);
        store_slot(&mut self.enc, &self.layout, slot, reg)?;
        self.values[position].loc = Location::Slot(position as u32);
        self.free.push(reg);
        self.free
            .pop()
            .ok_or(LowerError::Invalid("spill did not free a register"))
    }

    fn free(&mut self, loc: Location) {
        if let Location::Reg(reg) = loc {
            self.free.push(reg);
        }
    }

    fn pop(&mut self) -> Result<Value, LowerError> {
        self.values
            .pop()
            .ok_or(LowerError::Invalid("value stack underflow"))
    }

    fn push(&mut self, ty: ValType, reg: Gpr) {
        self.values.push(Value {
            ty,
            loc: Location::Reg(reg),
        });
    }

    fn emit(&mut self, instr: &Instr) -> Result<(), LowerError> {
        let op = instr.op;
        match op {
            Op::LocalGet(index) => {
                let ty = instr.result.ok_or(LowerError::Invalid("local.get type"))?;
                let reg = self.alloc()?;
                let slot = self.layout.local_offset(index);
                load_slot(&mut self.enc, &self.layout, slot, reg)?;
                self.push(ty, reg);
            }
            Op::LocalSet(index) => {
                let value = self.pop()?;
                let reg = self.value_reg(value, SCRATCH0)?;
                let slot = self.layout.local_offset(index);
                store_slot(&mut self.enc, &self.layout, slot, reg)?;
                self.free(value.loc);
            }
            Op::LocalTee(index) => {
                let value = *self
                    .values
                    .last()
                    .ok_or(LowerError::Invalid("tee underflow"))?;
                let reg = self.value_reg(value, SCRATCH0)?;
                let slot = self.layout.local_offset(index);
                store_slot(&mut self.enc, &self.layout, slot, reg)?;
            }
            Op::I32Const(value) => {
                let reg = self.alloc()?;
                self.enc.materialize_u32(value as u32, reg);
                self.push(ValType::I32, reg);
            }
            Op::I64Const(value) => {
                let reg = self.alloc()?;
                self.enc.materialize_u64(value as u64, reg);
                self.push(ValType::I64, reg);
            }
            Op::Drop => {
                let value = self.pop()?;
                self.free(value.loc);
            }
            Op::Unreachable => {
                let offset = self.enc.len();
                self.enc.brk(0);
                self.traps.push(TrapSite {
                    offset,
                    wasm_offset: instr.wasm_offset,
                    kind: TrapKind::Unreachable,
                });
                self.returned = true;
                self.values.clear();
            }
            Op::Return => {
                self.emit_return()?;
                self.returned = true;
                self.values.clear();
            }
            Op::I32Eqz | Op::I64Eqz => {
                let value = self.pop()?;
                let size = Self::size(value.ty);
                let src = self.value_reg(value, SCRATCH0)?;
                self.enc.cmp_imm(size, src, 0, 0)?;
                let dst = self.alloc()?;
                self.enc.emit_instruction_word(super::encoder::cset_word(
                    DataSize::W,
                    dst,
                    Condition::Eq,
                )?);
                self.free(value.loc);
                self.push(ValType::I32, dst);
            }
            op if is_compare(op) => {
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let size = Self::size(lhs.ty);
                let lhs_reg = self.value_reg(lhs, SCRATCH0)?;
                let rhs_reg = self.value_reg(rhs, SCRATCH1)?;
                self.enc.cmp_reg(size, lhs_reg, rhs_reg, Shift::Lsl, 0)?;
                let dst = self.alloc()?;
                self.enc.emit_instruction_word(super::encoder::cset_word(
                    DataSize::W,
                    dst,
                    compare_condition(op),
                )?);
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push(ValType::I32, dst);
            }
            op if is_binary(op) => {
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let size = Self::size(lhs.ty);
                let lhs_reg = self.value_reg(lhs, SCRATCH0)?;
                let rhs_reg = self.value_reg(rhs, SCRATCH1)?;
                let dst = self.alloc()?;
                self.emit_binary(op, size, dst, lhs_reg, rhs_reg, instr.wasm_offset)?;
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push(lhs.ty, dst);
            }
            _ => return Err(LowerError::Unsupported("instruction")),
        }
        Ok(())
    }

    fn value_reg(&mut self, value: Value, scratch: Gpr) -> Result<Gpr, LowerError> {
        match value.loc {
            Location::Reg(reg) => Ok(reg),
            Location::Slot(index) => {
                let slot = self.layout.stack_offset(index);
                load_slot(&mut self.enc, &self.layout, slot, scratch)?;
                Ok(scratch)
            }
        }
    }

    fn emit_binary(
        &mut self,
        op: Op,
        size: DataSize,
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
        wasm_offset: usize,
    ) -> Result<(), LowerError> {
        match op {
            Op::I32Add | Op::I64Add => {
                self.enc.add_reg(size, dst, lhs, rhs, Shift::Lsl, 0)?;
            }
            Op::I32Sub | Op::I64Sub => {
                self.enc.sub_reg(size, dst, lhs, rhs, Shift::Lsl, 0)?;
            }
            Op::I32Mul | Op::I64Mul => {
                self.enc.mul(size, dst, lhs, rhs);
            }
            Op::I32And | Op::I64And => {
                self.enc.logical_shifted(
                    size,
                    LogicalOp::And,
                    dst,
                    lhs,
                    rhs,
                    Shift::Lsl,
                    0,
                    false,
                )?;
            }
            Op::I32Or | Op::I64Or => {
                self.enc.logical_shifted(
                    size,
                    LogicalOp::Orr,
                    dst,
                    lhs,
                    rhs,
                    Shift::Lsl,
                    0,
                    false,
                )?;
            }
            Op::I32Xor | Op::I64Xor => {
                self.enc.logical_shifted(
                    size,
                    LogicalOp::Eor,
                    dst,
                    lhs,
                    rhs,
                    Shift::Lsl,
                    0,
                    false,
                )?;
            }
            Op::I32Shl | Op::I64Shl => {
                self.enc.shift_reg(size, Shift::Lsl, dst, lhs, rhs)?;
            }
            Op::I32ShrS | Op::I64ShrS => {
                self.enc.shift_reg(size, Shift::Asr, dst, lhs, rhs)?;
            }
            Op::I32ShrU | Op::I64ShrU => {
                self.enc.shift_reg(size, Shift::Lsr, dst, lhs, rhs)?;
            }
            Op::I32DivS | Op::I64DivS | Op::I32DivU | Op::I64DivU => {
                self.zero_check(size, rhs, wasm_offset)?;
                let signed = matches!(op, Op::I32DivS | Op::I64DivS);
                if signed {
                    self.overflow_check(size, lhs, rhs, wasm_offset)?;
                }
                self.enc.divide(size, signed, dst, lhs, rhs);
            }
            Op::I32RemS | Op::I64RemS | Op::I32RemU | Op::I64RemU => {
                self.zero_check(size, rhs, wasm_offset)?;
                let signed = matches!(op, Op::I32RemS | Op::I64RemS);
                let quotient = self.alloc()?;
                self.enc.divide(size, signed, quotient, lhs, rhs);
                self.enc
                    .emit_instruction_word(madd_msub_word(size, dst, quotient, rhs, lhs, true));
                self.free(Location::Reg(quotient));
            }
            _ => return Err(LowerError::Unsupported("binary op")),
        }
        Ok(())
    }

    /// Rejects `INT_MIN / -1`, which traps in Wasm but is defined in AArch64.
    fn overflow_check(
        &mut self,
        size: DataSize,
        lhs: Gpr,
        rhs: Gpr,
        wasm_offset: usize,
    ) -> Result<(), LowerError> {
        let ok = self.enc.new_label();
        let temp = self.alloc()?;
        match size {
            DataSize::W => {
                self.enc.materialize_u32(i32::MIN as u32, temp);
                self.enc.cmp_reg(size, lhs, temp, Shift::Lsl, 0)?;
                self.enc
                    .b_cond_label(Condition::Ne, ok)
                    .map_err(|_| LowerError::Invalid("branch"))?;
                self.enc.materialize_u32(u32::MAX, temp);
            }
            DataSize::X => {
                self.enc.materialize_u64(i64::MIN as u64, temp);
                self.enc.cmp_reg(size, lhs, temp, Shift::Lsl, 0)?;
                self.enc
                    .b_cond_label(Condition::Ne, ok)
                    .map_err(|_| LowerError::Invalid("branch"))?;
                self.enc.materialize_u64(u64::MAX, temp);
            }
        }
        self.enc.cmp_reg(size, rhs, temp, Shift::Lsl, 0)?;
        self.enc
            .b_cond_label(Condition::Ne, ok)
            .map_err(|_| LowerError::Invalid("branch"))?;
        let offset = self.enc.len();
        self.enc.brk(0);
        self.traps.push(TrapSite {
            offset,
            wasm_offset,
            kind: TrapKind::IntegerOverflow,
        });
        self.enc
            .bind_label(ok)
            .map_err(|_| LowerError::Invalid("label"))?;
        self.free(Location::Reg(temp));
        Ok(())
    }

    fn zero_check(
        &mut self,
        size: DataSize,
        divisor: Gpr,
        wasm_offset: usize,
    ) -> Result<(), LowerError> {
        let ok = self.enc.new_label();
        self.enc.cmp_imm(size, divisor, 0, 0)?;
        self.enc
            .b_cond_label(Condition::Ne, ok)
            .map_err(|_| LowerError::Invalid("branch"))?;
        let offset = self.enc.len();
        self.enc.brk(0);
        self.traps.push(TrapSite {
            offset,
            wasm_offset,
            kind: TrapKind::IntegerDivideByZero,
        });
        self.enc
            .bind_label(ok)
            .map_err(|_| LowerError::Invalid("label"))?;
        Ok(())
    }

    fn emit_return(&mut self) -> Result<(), LowerError> {
        if let Some(value) = self.values.last().copied() {
            let size = Self::size(value.ty);
            match value.loc {
                Location::Reg(reg) => {
                    self.enc.mov_reg(size, RETURN, reg);
                }
                Location::Slot(index) => {
                    let slot = self.layout.stack_offset(index);
                    load_slot(&mut self.enc, &self.layout, slot, RETURN)?;
                }
            }
        }
        emit_epilogue(&mut self.enc, &self.layout)?;
        Ok(())
    }

    fn finish(&mut self, result: Option<ValType>) -> Result<(), LowerError> {
        if let Some(expected) = result {
            let value = self
                .values
                .last()
                .copied()
                .ok_or(LowerError::Invalid("missing result"))?;
            if value.ty != expected {
                return Err(LowerError::Invalid("result type mismatch"));
            }
        }
        self.emit_return()
    }
}

fn is_compare(op: Op) -> bool {
    matches!(
        op,
        Op::I32Eq
            | Op::I32Ne
            | Op::I32LtS
            | Op::I32LtU
            | Op::I32GtS
            | Op::I32GtU
            | Op::I32LeS
            | Op::I32LeU
            | Op::I32GeS
            | Op::I32GeU
            | Op::I64Eq
            | Op::I64Ne
            | Op::I64LtS
            | Op::I64LtU
            | Op::I64GtS
            | Op::I64GtU
            | Op::I64LeS
            | Op::I64LeU
            | Op::I64GeS
            | Op::I64GeU
    )
}

fn compare_condition(op: Op) -> Condition {
    match op {
        Op::I32Eq | Op::I64Eq => Condition::Eq,
        Op::I32Ne | Op::I64Ne => Condition::Ne,
        Op::I32LtS | Op::I64LtS => Condition::Lt,
        Op::I32LtU | Op::I64LtU => Condition::Lo,
        Op::I32GtS | Op::I64GtS => Condition::Gt,
        Op::I32GtU | Op::I64GtU => Condition::Hi,
        Op::I32LeS | Op::I64LeS => Condition::Le,
        Op::I32LeU | Op::I64LeU => Condition::Ls,
        Op::I32GeS | Op::I64GeS => Condition::Ge,
        Op::I32GeU | Op::I64GeU => Condition::Hs,
        _ => Condition::Eq,
    }
}

fn is_binary(op: Op) -> bool {
    matches!(
        op,
        Op::I32Add
            | Op::I32Sub
            | Op::I32Mul
            | Op::I32DivS
            | Op::I32DivU
            | Op::I32RemS
            | Op::I32RemU
            | Op::I32And
            | Op::I32Or
            | Op::I32Xor
            | Op::I32Shl
            | Op::I32ShrS
            | Op::I32ShrU
            | Op::I64Add
            | Op::I64Sub
            | Op::I64Mul
            | Op::I64DivS
            | Op::I64DivU
            | Op::I64RemS
            | Op::I64RemU
            | Op::I64And
            | Op::I64Or
            | Op::I64Xor
            | Op::I64Shl
            | Op::I64ShrS
            | Op::I64ShrU
    )
}
