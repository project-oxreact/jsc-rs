// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! A pure reference evaluator for the decoded instruction subset.
//!
//! The ARM64 backend emits bytes but never runs them. Tests compare this
//! evaluator with the Rust Wasm interpreter on the same bounded modules; it
//! checks that the instruction decoding, operand order, wrapping arithmetic,
//! comparisons and trap conditions match the interpreter's semantics. It is not
//! a second execution engine for production use.

use super::emulate::{IndirectTable, TableFunction};
use super::encoder::{MemOp, MemSize};
use super::lower::{Instr, MAX_TABLE_ENTRIES, Op, SaturatingOp, TrapKind};
use crate::wasm_module::ValType;

/// Evaluates `instructions` with `locals` (parameters first) and returns the
/// function result, or the trap the Wasm semantics prescribe.
pub fn evaluate(instructions: &[Instr], locals: &[i64]) -> Result<Vec<i64>, TrapKind> {
    evaluate_memory(instructions, locals, &mut [])
}

/// Evaluates with mutable scalar globals.
pub fn evaluate_with_globals(
    instructions: &[Instr],
    locals: &[i64],
    globals: &mut [i64],
) -> Result<Vec<i64>, TrapKind> {
    evaluate_memory_grow_globals(
        instructions,
        locals,
        &mut [],
        0,
        globals,
        &mut IndirectTable::default(),
    )
    .map(|(values, _)| values)
}

/// Evaluates with mutable scalar globals and a function table.
pub fn evaluate_with_table(
    instructions: &[Instr],
    locals: &[i64],
    globals: &mut [i64],
    table: &mut IndirectTable,
) -> Result<Vec<i64>, TrapKind> {
    evaluate_memory_grow_globals(instructions, locals, &mut [], 0, globals, table)
        .map(|(values, _)| values)
}

/// Evaluates with a linear memory image for loads, stores, `memory.size` and
/// `memory.grow`. The slice is the maximum capacity and `initial_len` is the
/// current length; the final length is returned alongside the result.
pub fn evaluate_memory_grow(
    instructions: &[Instr],
    locals: &[i64],
    memory: &mut [u8],
    initial_len: usize,
) -> Result<(Vec<i64>, usize), TrapKind> {
    evaluate_memory_grow_globals(
        instructions,
        locals,
        memory,
        initial_len,
        &mut [],
        &mut IndirectTable::default(),
    )
}

fn evaluate_memory_grow_globals(
    instructions: &[Instr],
    locals: &[i64],
    memory: &mut [u8],
    initial_len: usize,
    globals: &mut [i64],
    table: &mut IndirectTable,
) -> Result<(Vec<i64>, usize), TrapKind> {
    if initial_len > memory.len() {
        return Err(TrapKind::OutOfBoundsMemory);
    }
    let mut memory_len = initial_len;
    let mut locals = locals.to_vec();
    let mut stack: Vec<(ValType, i64)> = Vec::new();
    let mut pc = 0usize;
    while pc < instructions.len() {
        let instr = &instructions[pc];
        match instr.op {
            Op::GlobalGet(index) => {
                let ty = instr.result.ok_or(TrapKind::Unreachable)?;
                let value = *globals.get(index as usize).ok_or(TrapKind::Unreachable)?;
                stack.push((ty, value));
            }
            Op::GlobalSet(index) => {
                let (_, value) = pop(&mut stack)?;
                *globals
                    .get_mut(index as usize)
                    .ok_or(TrapKind::Unreachable)? = value;
            }
            Op::RefNull => stack.push((ValType::FuncRef, 0)),
            Op::RefFunc { function, imported } => {
                let value = if imported {
                    0x8000_0000u64 | u64::from(function + 1)
                } else {
                    0x4000_0000u64 | u64::from(function + 1)
                };
                stack.push((ValType::FuncRef, value as i64));
            }
            Op::RefIsNull => {
                let (_, value) = pop(&mut stack)?;
                push_i32(&mut stack, (value == 0) as i32);
            }
            Op::TableGet(_) => {
                let (_, index) = pop(&mut stack)?;
                let entry = table
                    .entries
                    .get(index as u32 as usize)
                    .copied()
                    .ok_or(TrapKind::OutOfBoundsTable)?;
                stack.push((ValType::FuncRef, reference_encode_ref(entry)));
            }
            Op::TableSet(_) => {
                let (_, value) = pop(&mut stack)?;
                let (_, index) = pop(&mut stack)?;
                let slot = table
                    .entries
                    .get_mut(index as u32 as usize)
                    .ok_or(TrapKind::OutOfBoundsTable)?;
                *slot = reference_decode_ref(value);
                table.generation = table.generation.wrapping_add(1);
            }
            Op::TableSize(_) => push_i32(&mut stack, table.entries.len() as u32 as i32),
            Op::TableGrow(_) => {
                let (_, delta) = pop(&mut stack)?;
                let (_, fill) = pop(&mut stack)?;
                let delta = delta as u32;
                let maximum = table
                    .maximum
                    .map_or(MAX_TABLE_ENTRIES, |maximum| maximum.min(MAX_TABLE_ENTRIES));
                let old = table.entries.len() as u32;
                if old.checked_add(delta).is_none_or(|new| new > maximum) {
                    push_i32(&mut stack, -1);
                } else {
                    table
                        .entries
                        .resize((old + delta) as usize, reference_decode_ref(fill));
                    if delta != 0 {
                        table.generation = table.generation.wrapping_add(1);
                    }
                    push_i32(&mut stack, old as i32);
                }
            }
            Op::TableFill(_) => {
                let (_, count) = pop(&mut stack)?;
                let (_, fill) = pop(&mut stack)?;
                let (_, offset) = pop(&mut stack)?;
                let start = offset as u32;
                let count = count as u32;
                let end = start.checked_add(count).ok_or(TrapKind::OutOfBoundsTable)?;
                let slots = table
                    .entries
                    .get_mut(start as usize..end as usize)
                    .ok_or(TrapKind::OutOfBoundsTable)?;
                slots.fill(reference_decode_ref(fill));
                if count != 0 {
                    table.generation = table.generation.wrapping_add(1);
                }
            }
            Op::TableCopy { .. } => {
                let (_, count) = pop(&mut stack)?;
                let (_, source) = pop(&mut stack)?;
                let (_, destination) = pop(&mut stack)?;
                let count = count as u32;
                let source = source as u32;
                let destination = destination as u32;
                let source_end = source
                    .checked_add(count)
                    .ok_or(TrapKind::OutOfBoundsTable)?;
                let destination_end = destination
                    .checked_add(count)
                    .ok_or(TrapKind::OutOfBoundsTable)?;
                if source_end as usize > table.entries.len()
                    || destination_end as usize > table.entries.len()
                {
                    return Err(TrapKind::OutOfBoundsTable);
                }
                table
                    .entries
                    .copy_within(source as usize..source_end as usize, destination as usize);
                if count != 0 {
                    table.generation = table.generation.wrapping_add(1);
                }
            }
            Op::TableInit { segment, .. } => {
                let (_, count) = pop(&mut stack)?;
                let (_, source) = pop(&mut stack)?;
                let (_, destination) = pop(&mut stack)?;
                let count = count as u32;
                let source = source as u32;
                let destination = destination as u32;
                let source_end = source
                    .checked_add(count)
                    .ok_or(TrapKind::OutOfBoundsTable)?;
                let destination_end = destination
                    .checked_add(count)
                    .ok_or(TrapKind::OutOfBoundsTable)?;
                let Some(items) = table
                    .elements
                    .get(segment as usize)
                    .and_then(Option::as_ref)
                else {
                    if count == 0 {
                        pc += 1;
                        continue;
                    }
                    return Err(TrapKind::OutOfBoundsTable);
                };
                if source_end as usize > items.len()
                    || destination_end as usize > table.entries.len()
                {
                    return Err(TrapKind::OutOfBoundsTable);
                }
                table.entries[destination as usize..destination_end as usize]
                    .copy_from_slice(&items[source as usize..source_end as usize]);
                if count != 0 {
                    table.generation = table.generation.wrapping_add(1);
                }
            }
            Op::ElemDrop(segment) => {
                if let Some(slot) = table.elements.get_mut(segment as usize) {
                    *slot = None;
                }
            }
            Op::LocalGet(index) => {
                let ty = instr.result.ok_or(TrapKind::Unreachable)?;
                let value = *locals.get(index as usize).ok_or(TrapKind::Unreachable)?;
                stack.push((ty, value));
            }
            Op::LocalSet(index) => {
                let (_, value) = pop(&mut stack)?;
                let slot = locals
                    .get_mut(index as usize)
                    .ok_or(TrapKind::Unreachable)?;
                *slot = value;
            }
            Op::LocalTee(index) => {
                let value = *stack.last().ok_or(TrapKind::Unreachable)?;
                let slot = locals
                    .get_mut(index as usize)
                    .ok_or(TrapKind::Unreachable)?;
                *slot = value.1;
            }
            Op::I32Const(value) => stack.push((ValType::I32, i64::from(value))),
            Op::I64Const(value) => stack.push((ValType::I64, value)),
            Op::Drop => {
                stack.pop();
            }
            Op::Unreachable => return Err(TrapKind::Unreachable),
            Op::Return { results } => {
                return Ok((
                    take_values(&mut stack, results.len())?
                        .into_iter()
                        .map(|(_, value)| value)
                        .collect(),
                    memory_len,
                ));
            }
            Op::Block { .. } | Op::Loop { .. } | Op::End { .. } => {}
            Op::If { else_target, .. } => {
                let (_, condition) = pop(&mut stack)?;
                if condition as i32 == 0 {
                    pc = else_target + 1;
                    continue;
                }
            }
            Op::Else { end, .. } => {
                pc = end;
                continue;
            }
            Op::Br {
                target,
                values,
                target_base,
                ..
            } => {
                let carried = take_values(&mut stack, values.len())?;
                stack.truncate(target_base as usize);
                stack.extend(carried);
                pc = target;
                continue;
            }
            Op::BrIf {
                target,
                values,
                target_base,
                ..
            } => {
                let (_, condition) = pop(&mut stack)?;
                if condition as i32 != 0 {
                    let carried = take_values(&mut stack, values.len())?;
                    stack.truncate(target_base as usize);
                    stack.extend(carried);
                    pc = target;
                    continue;
                }
            }
            Op::BrTable {
                entries,
                count,
                default,
            } => {
                let (_, index) = pop(&mut stack)?;
                let entry = if (0..i64::from(count)).contains(&index) {
                    entries[index as usize]
                } else {
                    default
                };
                let carried = take_values(&mut stack, entry.values.len())?;
                stack.truncate(entry.target_base as usize);
                stack.extend(carried);
                pc = entry.target;
                continue;
            }
            Op::Select(ty) => {
                let (_, condition) = pop(&mut stack)?;
                let (_, rhs) = pop(&mut stack)?;
                let (_, lhs) = pop(&mut stack)?;
                stack.push((ty, if condition as i32 != 0 { lhs } else { rhs }));
            }
            Op::Load {
                size,
                op,
                result,
                offset,
            } => {
                let (_, pointer) = pop(&mut stack)?;
                let (address, end) = memory_range(pointer, offset, size, memory_len)?;
                let mut word = 0u64;
                for (index, &byte) in memory[address..end].iter().enumerate() {
                    word |= u64::from(byte) << (8 * index);
                }
                let bits = u32::from(size.bytes()) * 8;
                if matches!(result, ValType::F32 | ValType::F64) {
                    stack.push((result, word as i64));
                    pc += 1;
                    continue;
                }
                let value = match op {
                    MemOp::Load => word,
                    MemOp::LoadSigned => match size {
                        MemSize::B | MemSize::H => u64::from(sign_extend(word, bits) as i32 as u32),
                        MemSize::W => sign_extend(word, 32) as u64,
                        MemSize::X => return Err(TrapKind::Unreachable),
                    },
                    MemOp::LoadSignedTo64 => sign_extend(word, bits) as u64,
                    MemOp::Store => return Err(TrapKind::Unreachable),
                };
                match result {
                    ValType::I32 => push_i32(&mut stack, value as u32 as i32),
                    ValType::I64 => stack.push((ValType::I64, value as i64)),
                    _ => return Err(TrapKind::Unreachable),
                }
            }
            Op::Store {
                size,
                value: _,
                offset,
            } => {
                let (_, value) = pop(&mut stack)?;
                let (_, pointer) = pop(&mut stack)?;
                let (address, end) = memory_range(pointer, offset, size, memory_len)?;
                // Store the low bytes of the raw value for both integer and FP stores.
                memory[address..end].copy_from_slice(&value.to_le_bytes()[..end - address]);
            }
            Op::MemorySize => {
                push_i32(&mut stack, (memory_len / 65536) as i32);
            }
            Op::MemoryGrow => {
                let (_, delta) = pop(&mut stack)?;
                let old_pages = (memory_len / 65536) as i32;
                let delta = delta as u32 as usize;
                let new_len = delta
                    .checked_mul(65536)
                    .and_then(|growth| memory_len.checked_add(growth));
                if let Some(new_len) = new_len.filter(|&length| length <= memory.len()) {
                    memory[memory_len..new_len].fill(0);
                    memory_len = new_len;
                    push_i32(&mut stack, old_pages);
                } else {
                    push_i32(&mut stack, -1);
                }
            }
            Op::F32Const(bits) => stack.push((ValType::F32, i64::from(bits))),
            Op::F32Add | Op::F32Sub | Op::F32Mul | Op::F32Div | Op::F32Min | Op::F32Max => {
                let rhs = f32::from_bits(pop(&mut stack)?.1 as u32);
                let lhs = f32::from_bits(pop(&mut stack)?.1 as u32);
                let value = match instr.op {
                    Op::F32Add => lhs + rhs,
                    Op::F32Sub => lhs - rhs,
                    Op::F32Mul => lhs * rhs,
                    Op::F32Div => lhs / rhs,
                    Op::F32Min => wasm_f32_min(lhs, rhs),
                    Op::F32Max => wasm_f32_max(lhs, rhs),
                    _ => unreachable!(),
                };
                stack.push((ValType::F32, i64::from(value.to_bits())));
            }
            Op::F32Abs
            | Op::F32Neg
            | Op::F32Sqrt
            | Op::F32Ceil
            | Op::F32Floor
            | Op::F32Trunc
            | Op::F32Nearest => {
                let value = f32::from_bits(pop(&mut stack)?.1 as u32);
                let value = match instr.op {
                    Op::F32Abs => value.abs(),
                    Op::F32Neg => -value,
                    Op::F32Sqrt => value.sqrt(),
                    Op::F32Ceil => value.ceil(),
                    Op::F32Floor => value.floor(),
                    Op::F32Trunc => value.trunc(),
                    Op::F32Nearest => value.round_ties_even(),
                    _ => unreachable!(),
                };
                stack.push((ValType::F32, i64::from(value.to_bits())));
            }
            Op::F32Eq | Op::F32Ne | Op::F32Lt | Op::F32Gt | Op::F32Le | Op::F32Ge => {
                let rhs = f32::from_bits(pop(&mut stack)?.1 as u32);
                let lhs = f32::from_bits(pop(&mut stack)?.1 as u32);
                let value = match instr.op {
                    Op::F32Eq => lhs == rhs,
                    Op::F32Ne => lhs != rhs,
                    Op::F32Lt => lhs < rhs,
                    Op::F32Gt => lhs > rhs,
                    Op::F32Le => lhs <= rhs,
                    Op::F32Ge => lhs >= rhs,
                    _ => unreachable!(),
                };
                push_i32(&mut stack, value as i32);
            }
            Op::F32ConvertI32S => {
                let value = pop(&mut stack)?.1 as i32;
                stack.push((ValType::F32, i64::from((value as f32).to_bits())));
            }
            Op::F32ConvertI32U => {
                let value = pop(&mut stack)?.1 as u32;
                stack.push((ValType::F32, i64::from((value as f32).to_bits())));
            }
            Op::F32ConvertI64S => {
                let value = pop(&mut stack)?.1;
                stack.push((ValType::F32, i64::from((value as f32).to_bits())));
            }
            Op::F32ConvertI64U => {
                let value = pop(&mut stack)?.1 as u64;
                stack.push((ValType::F32, i64::from((value as f32).to_bits())));
            }
            Op::I32TruncF32S => {
                let value = f32::from_bits(pop(&mut stack)?.1 as u32);
                let truncated = value.trunc();
                if value.is_nan() || !(-2147483648.0..2147483648.0).contains(&truncated) {
                    return Err(TrapKind::OutOfBoundsTrunc);
                }
                push_i32(&mut stack, truncated as i32);
            }
            Op::I32TruncF32U => {
                let value = f32::from_bits(pop(&mut stack)?.1 as u32);
                let truncated = value.trunc();
                if value.is_nan() || !(0.0..4294967296.0).contains(&truncated) {
                    return Err(TrapKind::OutOfBoundsTrunc);
                }
                push_i32(&mut stack, truncated as u32 as i32);
            }
            Op::I64TruncF32S => {
                let value = f32::from_bits(pop(&mut stack)?.1 as u32);
                let truncated = value.trunc();
                if value.is_nan()
                    || !(-9223372036854775808.0..9223372036854775808.0).contains(&truncated)
                {
                    return Err(TrapKind::OutOfBoundsTrunc);
                }
                stack.push((ValType::I64, truncated as i64));
            }
            Op::I64TruncF32U => {
                let value = f32::from_bits(pop(&mut stack)?.1 as u32);
                let truncated = value.trunc();
                if value.is_nan() || !(0.0..18446744073709551616.0).contains(&truncated) {
                    return Err(TrapKind::OutOfBoundsTrunc);
                }
                stack.push((ValType::I64, truncated as u64 as i64));
            }
            Op::F32DemoteF64 => {
                let value = f64::from_bits(pop(&mut stack)?.1 as u64);
                stack.push((ValType::F32, i64::from((value as f32).to_bits())));
            }
            Op::F64PromoteF32 => {
                let value = f32::from_bits(pop(&mut stack)?.1 as u32);
                stack.push((ValType::F64, (value as f64).to_bits() as i64));
            }
            Op::I32ReinterpretF32 => {
                let value = pop(&mut stack)?.1;
                push_i32(&mut stack, value as u32 as i32);
            }
            Op::F32ReinterpretI32 => {
                let value = pop(&mut stack)?.1;
                stack.push((ValType::F32, i64::from(value as u32)));
            }
            Op::I32WrapI64 => {
                let value = pop(&mut stack)?.1;
                push_i32(&mut stack, value as i32);
            }
            Op::I64ExtendI32S => {
                let value = pop(&mut stack)?.1 as i32;
                stack.push((ValType::I64, i64::from(value)));
            }
            Op::I64ExtendI32U => {
                let value = pop(&mut stack)?.1 as u32;
                stack.push((ValType::I64, i64::from(value)));
            }
            Op::I32Extend8S => {
                let value = pop(&mut stack)?.1 as u8 as i8;
                push_i32(&mut stack, i32::from(value));
            }
            Op::I32Extend16S => {
                let value = pop(&mut stack)?.1 as u16 as i16;
                push_i32(&mut stack, i32::from(value));
            }
            Op::I64Extend8S => {
                let value = pop(&mut stack)?.1 as u8 as i8;
                stack.push((ValType::I64, i64::from(value)));
            }
            Op::I64Extend16S => {
                let value = pop(&mut stack)?.1 as u16 as i16;
                stack.push((ValType::I64, i64::from(value)));
            }
            Op::I64Extend32S => {
                let value = pop(&mut stack)?.1;
                stack.push((ValType::I64, i64::from(value as i32)));
            }
            Op::F32Copysign => {
                let rhs = f32::from_bits(pop(&mut stack)?.1 as u32);
                let lhs = f32::from_bits(pop(&mut stack)?.1 as u32);
                let bits = (lhs.to_bits() & 0x7fff_ffff) | (rhs.to_bits() & 0x8000_0000);
                stack.push((ValType::F32, i64::from(bits)));
            }
            Op::F64Copysign => {
                let rhs = f64::from_bits(pop(&mut stack)?.1 as u64);
                let lhs = f64::from_bits(pop(&mut stack)?.1 as u64);
                let bits = (lhs.to_bits() & 0x7fff_ffff_ffff_ffff)
                    | (rhs.to_bits() & 0x8000_0000_0000_0000);
                stack.push((ValType::F64, bits as i64));
            }
            Op::TruncSat(sat) => {
                let value = pop(&mut stack)?.1;
                let result = match sat {
                    SaturatingOp::I32F32S => {
                        i64::from(reference_sat_i32_s(f64::from(f32::from_bits(value as u32))))
                    }
                    SaturatingOp::I32F32U => i64::from(reference_sat_i32_u(f64::from(
                        f32::from_bits(value as u32),
                    )) as i32),
                    SaturatingOp::I32F64S => {
                        i64::from(reference_sat_i32_s(f64::from_bits(value as u64)))
                    }
                    SaturatingOp::I32F64U => {
                        i64::from(reference_sat_i32_u(f64::from_bits(value as u64)) as i32)
                    }
                    SaturatingOp::I64F32S => {
                        reference_sat_i64_s(f64::from(f32::from_bits(value as u32)))
                    }
                    SaturatingOp::I64F32U => {
                        reference_sat_i64_u(f64::from(f32::from_bits(value as u32))) as i64
                    }
                    SaturatingOp::I64F64S => reference_sat_i64_s(f64::from_bits(value as u64)),
                    SaturatingOp::I64F64U => {
                        reference_sat_i64_u(f64::from_bits(value as u64)) as i64
                    }
                };
                stack.push((sat.result(), result));
            }
            Op::F64Const(bits) => stack.push((ValType::F64, bits as i64)),
            Op::F64Add | Op::F64Sub | Op::F64Mul | Op::F64Div | Op::F64Min | Op::F64Max => {
                let rhs = f64::from_bits(pop(&mut stack)?.1 as u64);
                let lhs = f64::from_bits(pop(&mut stack)?.1 as u64);
                let value = match instr.op {
                    Op::F64Add => lhs + rhs,
                    Op::F64Sub => lhs - rhs,
                    Op::F64Mul => lhs * rhs,
                    Op::F64Div => lhs / rhs,
                    Op::F64Min => wasm_f64_min(lhs, rhs),
                    Op::F64Max => wasm_f64_max(lhs, rhs),
                    _ => unreachable!(),
                };
                stack.push((ValType::F64, value.to_bits() as i64));
            }
            Op::F64Abs
            | Op::F64Neg
            | Op::F64Sqrt
            | Op::F64Ceil
            | Op::F64Floor
            | Op::F64Trunc
            | Op::F64Nearest => {
                let value = f64::from_bits(pop(&mut stack)?.1 as u64);
                let value = match instr.op {
                    Op::F64Abs => value.abs(),
                    Op::F64Neg => -value,
                    Op::F64Sqrt => value.sqrt(),
                    Op::F64Ceil => value.ceil(),
                    Op::F64Floor => value.floor(),
                    Op::F64Trunc => value.trunc(),
                    Op::F64Nearest => value.round_ties_even(),
                    _ => unreachable!(),
                };
                stack.push((ValType::F64, value.to_bits() as i64));
            }
            Op::F64Eq | Op::F64Ne | Op::F64Lt | Op::F64Gt | Op::F64Le | Op::F64Ge => {
                let rhs = f64::from_bits(pop(&mut stack)?.1 as u64);
                let lhs = f64::from_bits(pop(&mut stack)?.1 as u64);
                let value = match instr.op {
                    Op::F64Eq => lhs == rhs,
                    Op::F64Ne => lhs != rhs,
                    Op::F64Lt => lhs < rhs,
                    Op::F64Gt => lhs > rhs,
                    Op::F64Le => lhs <= rhs,
                    Op::F64Ge => lhs >= rhs,
                    _ => unreachable!(),
                };
                push_i32(&mut stack, value as i32);
            }
            Op::F64ConvertI32S => {
                let (_, value) = pop(&mut stack)?;
                let converted = (value as i32) as f64;
                stack.push((ValType::F64, converted.to_bits() as i64));
            }
            Op::F64ConvertI32U => {
                let (_, value) = pop(&mut stack)?;
                let converted = (value as u32) as f64;
                stack.push((ValType::F64, converted.to_bits() as i64));
            }
            Op::F64ConvertI64S => {
                let (_, value) = pop(&mut stack)?;
                let converted = value as f64;
                stack.push((ValType::F64, converted.to_bits() as i64));
            }
            Op::F64ConvertI64U => {
                let (_, value) = pop(&mut stack)?;
                let converted = (value as u64) as f64;
                stack.push((ValType::F64, converted.to_bits() as i64));
            }
            Op::I32TruncF64S => {
                let (_, value) = pop(&mut stack)?;
                let x = f64::from_bits(value as u64);
                let truncated = x.trunc();
                if x.is_nan() || !(-2147483648.0..2147483648.0).contains(&truncated) {
                    return Err(TrapKind::OutOfBoundsTrunc);
                }
                push_i32(&mut stack, truncated as i32);
            }
            Op::I32TruncF64U => {
                let (_, value) = pop(&mut stack)?;
                let x = f64::from_bits(value as u64);
                let truncated = x.trunc();
                if x.is_nan() || !(0.0..4294967296.0).contains(&truncated) {
                    return Err(TrapKind::OutOfBoundsTrunc);
                }
                push_i32(&mut stack, truncated as u32 as i32);
            }
            Op::I64TruncF64S => {
                let (_, value) = pop(&mut stack)?;
                let x = f64::from_bits(value as u64);
                let truncated = x.trunc();
                if x.is_nan()
                    || !(-9223372036854775808.0..9223372036854775808.0).contains(&truncated)
                {
                    return Err(TrapKind::OutOfBoundsTrunc);
                }
                stack.push((ValType::I64, truncated as i64));
            }
            Op::I64TruncF64U => {
                let (_, value) = pop(&mut stack)?;
                let x = f64::from_bits(value as u64);
                let truncated = x.trunc();
                if x.is_nan() || !(0.0..18446744073709551616.0).contains(&truncated) {
                    return Err(TrapKind::OutOfBoundsTrunc);
                }
                stack.push((ValType::I64, truncated as u64 as i64));
            }
            Op::I64ReinterpretF64 => {
                let (_, value) = pop(&mut stack)?;
                stack.push((ValType::I64, value));
            }
            Op::F64ReinterpretI64 => {
                let (_, value) = pop(&mut stack)?;
                stack.push((ValType::F64, value));
            }
            Op::I32Eqz => {
                let (_, value) = pop(&mut stack)?;
                push_i32(&mut stack, (value as i32 == 0) as i32);
            }
            Op::I64Eqz => {
                let (_, value) = pop(&mut stack)?;
                push_i32(&mut stack, (value == 0) as i32);
            }
            Op::I32Eq
            | Op::I32Ne
            | Op::I32LtS
            | Op::I32LtU
            | Op::I32GtS
            | Op::I32GtU
            | Op::I32LeS
            | Op::I32LeU
            | Op::I32GeS
            | Op::I32GeU => {
                let rhs = pop(&mut stack)?.1 as i32;
                let lhs = pop(&mut stack)?.1 as i32;
                push_i32(&mut stack, compare_i32(instr.op, lhs, rhs) as i32);
            }
            Op::I64Eq
            | Op::I64Ne
            | Op::I64LtS
            | Op::I64LtU
            | Op::I64GtS
            | Op::I64GtU
            | Op::I64LeS
            | Op::I64LeU
            | Op::I64GeS
            | Op::I64GeU => {
                let rhs = pop(&mut stack)?.1;
                let lhs = pop(&mut stack)?.1;
                push_i32(&mut stack, compare_i64(instr.op, lhs, rhs) as i32);
            }
            op if is_i32_binary(op) => {
                let rhs = pop(&mut stack)?.1 as i32;
                let lhs = pop(&mut stack)?.1 as i32;
                let value = eval_i32(op, lhs, rhs)?;
                push_i32(&mut stack, value);
            }
            op if is_i64_binary(op) => {
                let rhs = pop(&mut stack)?.1;
                let lhs = pop(&mut stack)?.1;
                let value = eval_i64(op, lhs, rhs)?;
                stack.push((ValType::I64, value));
            }
            _ => return Err(TrapKind::Unreachable),
        }
        pc += 1;
    }
    Ok((result(&stack), memory_len))
}

/// Evaluates with a fixed linear-memory image.
pub fn evaluate_memory(
    instructions: &[Instr],
    locals: &[i64],
    memory: &mut [u8],
) -> Result<Vec<i64>, TrapKind> {
    evaluate_memory_grow(instructions, locals, memory, memory.len()).map(|(values, _)| values)
}

fn reference_sat_i32_s(value: f64) -> i32 {
    if value.is_nan() {
        0
    } else if value <= -2_147_483_648.0 {
        i32::MIN
    } else if value >= 2_147_483_648.0 {
        i32::MAX
    } else {
        value as i32
    }
}

fn reference_sat_i32_u(value: f64) -> u32 {
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= 4_294_967_296.0 {
        u32::MAX
    } else {
        value as u32
    }
}

fn reference_sat_i64_s(value: f64) -> i64 {
    if value.is_nan() {
        0
    } else if value <= -9_223_372_036_854_775_808.0 {
        i64::MIN
    } else if value >= 9_223_372_036_854_775_808.0 {
        i64::MAX
    } else {
        value as i64
    }
}

fn reference_sat_i64_u(value: f64) -> u64 {
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= 18_446_744_073_709_551_616.0 {
        u64::MAX
    } else {
        value as u64
    }
}

fn wasm_f32_min(lhs: f32, rhs: f32) -> f32 {
    if lhs.is_nan() || rhs.is_nan() {
        return f32::NAN;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if lhs.is_sign_negative() || rhs.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    lhs.min(rhs)
}

fn wasm_f32_max(lhs: f32, rhs: f32) -> f32 {
    if lhs.is_nan() || rhs.is_nan() {
        return f32::NAN;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if lhs.is_sign_negative() && rhs.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    lhs.max(rhs)
}

fn wasm_f64_min(lhs: f64, rhs: f64) -> f64 {
    if lhs.is_nan() || rhs.is_nan() {
        return f64::NAN;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if lhs.is_sign_negative() || rhs.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    lhs.min(rhs)
}

fn wasm_f64_max(lhs: f64, rhs: f64) -> f64 {
    if lhs.is_nan() || rhs.is_nan() {
        return f64::NAN;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if lhs.is_sign_negative() && rhs.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    lhs.max(rhs)
}

fn reference_encode_ref(entry: Option<TableFunction>) -> i64 {
    match entry {
        None => 0,
        Some(TableFunction::Defined(function)) => 0x4000_0000 | i64::from(function + 1),
        Some(TableFunction::Imported(function)) => 0x8000_0000 | i64::from(function + 1),
    }
}

fn reference_decode_ref(value: i64) -> Option<TableFunction> {
    let value = value as u32;
    if value == 0 {
        None
    } else if value & 0x8000_0000 != 0 {
        Some(TableFunction::Imported((value & 0x3fff_ffff) - 1))
    } else {
        Some(TableFunction::Defined((value & 0x3fff_ffff) - 1))
    }
}

fn sign_extend(value: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((value << shift) as i64) >> shift
}

fn memory_range(
    pointer: i64,
    offset: u32,
    size: MemSize,
    length: usize,
) -> Result<(usize, usize), TrapKind> {
    let address = (pointer as u32 as usize)
        .checked_add(offset as usize)
        .ok_or(TrapKind::OutOfBoundsMemory)?;
    let end = address
        .checked_add(size.bytes() as usize)
        .ok_or(TrapKind::OutOfBoundsMemory)?;
    if end > length {
        return Err(TrapKind::OutOfBoundsMemory);
    }
    Ok((address, end))
}

fn take_values(
    stack: &mut Vec<(ValType, i64)>,
    count: usize,
) -> Result<Vec<(ValType, i64)>, TrapKind> {
    if count > stack.len() {
        return Err(TrapKind::Unreachable);
    }
    let start = stack.len() - count;
    Ok(stack.split_off(start))
}

fn pop(stack: &mut Vec<(ValType, i64)>) -> Result<(ValType, i64), TrapKind> {
    stack.pop().ok_or(TrapKind::Unreachable)
}

fn push_i32(stack: &mut Vec<(ValType, i64)>, value: i32) {
    stack.push((ValType::I32, i64::from(value)));
}

fn result(stack: &[(ValType, i64)]) -> Vec<i64> {
    stack.iter().map(|&(_, value)| value).collect()
}

fn compare_i32(op: Op, lhs: i32, rhs: i32) -> bool {
    match op {
        Op::I32Eq => lhs == rhs,
        Op::I32Ne => lhs != rhs,
        Op::I32LtS => lhs < rhs,
        Op::I32LtU => (lhs as u32) < (rhs as u32),
        Op::I32GtS => lhs > rhs,
        Op::I32GtU => (lhs as u32) > (rhs as u32),
        Op::I32LeS => lhs <= rhs,
        Op::I32LeU => (lhs as u32) <= (rhs as u32),
        Op::I32GeS => lhs >= rhs,
        Op::I32GeU => (lhs as u32) >= (rhs as u32),
        _ => false,
    }
}

fn compare_i64(op: Op, lhs: i64, rhs: i64) -> bool {
    match op {
        Op::I64Eq => lhs == rhs,
        Op::I64Ne => lhs != rhs,
        Op::I64LtS => lhs < rhs,
        Op::I64LtU => (lhs as u64) < (rhs as u64),
        Op::I64GtS => lhs > rhs,
        Op::I64GtU => (lhs as u64) > (rhs as u64),
        Op::I64LeS => lhs <= rhs,
        Op::I64LeU => (lhs as u64) <= (rhs as u64),
        Op::I64GeS => lhs >= rhs,
        Op::I64GeU => (lhs as u64) >= (rhs as u64),
        _ => false,
    }
}

fn eval_i32(op: Op, lhs: i32, rhs: i32) -> Result<i32, TrapKind> {
    Ok(match op {
        Op::I32Add => lhs.wrapping_add(rhs),
        Op::I32Sub => lhs.wrapping_sub(rhs),
        Op::I32Mul => lhs.wrapping_mul(rhs),
        Op::I32DivS => lhs.checked_div(rhs).ok_or({
            if rhs == 0 {
                TrapKind::IntegerDivideByZero
            } else {
                TrapKind::IntegerOverflow
            }
        })?,
        Op::I32DivU => (lhs as u32)
            .checked_div(rhs as u32)
            .ok_or(TrapKind::IntegerDivideByZero)? as i32,
        Op::I32RemS => lhs.checked_rem(rhs).ok_or(TrapKind::IntegerDivideByZero)?,
        Op::I32RemU => (lhs as u32)
            .checked_rem(rhs as u32)
            .ok_or(TrapKind::IntegerDivideByZero)? as i32,
        Op::I32And => lhs & rhs,
        Op::I32Or => lhs | rhs,
        Op::I32Xor => lhs ^ rhs,
        Op::I32Shl => lhs.wrapping_shl(rhs as u32),
        Op::I32ShrS => lhs.wrapping_shr(rhs as u32),
        Op::I32ShrU => (lhs as u32).wrapping_shr(rhs as u32) as i32,
        _ => return Err(TrapKind::Unreachable),
    })
}

fn eval_i64(op: Op, lhs: i64, rhs: i64) -> Result<i64, TrapKind> {
    Ok(match op {
        Op::I64Add => lhs.wrapping_add(rhs),
        Op::I64Sub => lhs.wrapping_sub(rhs),
        Op::I64Mul => lhs.wrapping_mul(rhs),
        Op::I64DivS => lhs.checked_div(rhs).ok_or({
            if rhs == 0 {
                TrapKind::IntegerDivideByZero
            } else {
                TrapKind::IntegerOverflow
            }
        })?,
        Op::I64DivU => (lhs as u64)
            .checked_div(rhs as u64)
            .ok_or(TrapKind::IntegerDivideByZero)? as i64,
        Op::I64RemS => lhs.checked_rem(rhs).ok_or(TrapKind::IntegerDivideByZero)?,
        Op::I64RemU => (lhs as u64)
            .checked_rem(rhs as u64)
            .ok_or(TrapKind::IntegerDivideByZero)? as i64,
        Op::I64And => lhs & rhs,
        Op::I64Or => lhs | rhs,
        Op::I64Xor => lhs ^ rhs,
        Op::I64Shl => lhs.wrapping_shl(rhs as u32),
        Op::I64ShrS => lhs.wrapping_shr(rhs as u32),
        Op::I64ShrU => (lhs as u64).wrapping_shr(rhs as u32) as i64,
        _ => return Err(TrapKind::Unreachable),
    })
}

fn is_i32_binary(op: Op) -> bool {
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
    )
}

fn is_i64_binary(op: Op) -> bool {
    matches!(
        op,
        Op::I64Add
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
