// SPDX-License-Identifier: BSD-3-Clause
//! SSA construction. Local assignments only rename values. Inputs use a
//! private block ABI, with one unboxed word per live slot.

use super::Slot;
use crate::b3::{
    Opcode::{self, *},
    Origin, Procedure, Reg, Type, ValueId,
};
use crate::wasm_exec::compile::Op;
use crate::wasm_module::ValueType;
use std::collections::BTreeSet;

pub(super) fn arguments(p: &mut Procedure, input: &[Slot], at: Origin) -> Option<Vec<ValueId>> {
    input
        .iter()
        .enumerate()
        .map(|(i, &ty)| {
            let ty = ty.physical();
            let mut id = p.add_argument_reg(at, Reg::slot(u8::try_from(i).ok()?));
            if matches!(ty, Type::Int32 | Type::Float) {
                id = p.add_trunc(at, id).ok()?;
            }
            if ty.is_float() {
                id = p.add_bitwise_cast(at, id).ok()?;
            }
            Some(id)
        })
        .collect()
}

pub(super) fn emit(
    p: &mut Procedure,
    v: &mut Vec<ValueId>,
    op: Op,
    at: Origin,
    refs: &mut BTreeSet<ValueId>,
) -> Option<()> {
    let id = match op {
        // Half of a vector constant: a word like any other.
        Op::VectorHalf(word) => p.add_const64(at, word as i64),
        Op::Const(value) => {
            let id = p.add_const64(at, value as i64);
            refs.insert(id);
            id
        }
        Op::RefIsNull => {
            let id = v.pop()?;
            if !refs.contains(&id) {
                return None;
            }
            let zero = p.add_const64(at, 0);
            p.add_compare(Equal, at, id, zero).ok()?
        }
        Op::Number(bits, ty) => match ty {
            ValueType::I32 => p.add_const32(at, bits as i32),
            ValueType::I64 => p.add_const64(at, bits as i64),
            ValueType::F32 => p.add_const_float(at, f32::from_bits(bits as u32)),
            ValueType::F64 => p.add_const_double(at, f64::from_bits(bits)),
            _ => return None,
        },
        Op::LocalGet(i) => *v.get(i as usize)?,
        Op::LocalSet(i) | Op::LocalTee(i) => {
            let val = v.pop()?;
            let dst = v.get_mut(i as usize)?;
            if p.value(*dst).ty() != p.value(val).ty() || refs.contains(dst) != refs.contains(&val)
            {
                return None;
            }
            *dst = val;
            if matches!(op, Op::LocalSet(_)) {
                return Some(());
            }
            val
        }
        Op::Drop => {
            v.pop()?;
            return Some(());
        }
        Op::Select => {
            let cond = v.pop()?;
            let b = v.pop()?;
            let a = v.pop()?;
            if refs.contains(&a) != refs.contains(&b) {
                return None;
            }
            let id = p.add_select(at, cond, a, b).ok()?;
            if refs.contains(&a) {
                refs.insert(id);
            }
            id
        }
        Op::Numeric(n) => numeric(p, v, n, at)?,
        _ => return None,
    };
    v.push(id);
    Some(())
}

// Ordered by Wasm encoding. Integer division nodes retain trapping
// semantics in this tier even when the machine instruction would not.
const INT: &[Opcode] = &[
    Add, Sub, Mul, Div, UDiv, Mod, UMod, BitAnd, BitOr, BitXor, Shl, SShr, ZShr, RotL, RotR,
];
const CMP: &[Opcode] = &[
    Equal,
    NotEqual,
    LessThan,
    Below,
    GreaterThan,
    Above,
    LessEqual,
    BelowEqual,
    GreaterEqual,
    AboveEqual,
];
const FCMP: &[Opcode] = &[
    Equal,
    NotEqual,
    LessThan,
    GreaterThan,
    LessEqual,
    GreaterEqual,
];
const FLOAT: &[Opcode] = &[Add, Sub, Mul, Div, FMin, FMax];

fn binary(ty: Type) -> [(u8, &'static [Opcode]); 2] {
    match ty {
        Type::Int32 => [(0x46, CMP), (0x6a, INT)],
        Type::Int64 => [(0x51, CMP), (0x7c, INT)],
        Type::Float => [(0x5b, FCMP), (0x92, FLOAT)],
        Type::Double => [(0x61, FCMP), (0xa0, FLOAT)],
        Type::Void | Type::Tuple(_) => [(0, &[]), (0, &[])],
    }
}

pub(super) fn semantics(op: Opcode, ty: Type) -> Option<u8> {
    if matches!(ty, Type::Void | Type::Tuple(_)) {
        return None;
    }
    for (start, ops) in binary(ty) {
        if let Some(i) = ops.iter().position(|&o| o == op) {
            return Some(start + i as u8);
        }
    }
    Some(match op {
        Clz => {
            if ty == Type::Int32 {
                0x67
            } else {
                0x79
            }
        }
        Ctz => {
            if ty == Type::Int32 {
                0x68
            } else {
                0x7a
            }
        }
        Popcount => {
            if ty == Type::Int32 {
                0x69
            } else {
                0x7b
            }
        }
        Abs => {
            if ty == Type::Float {
                0x8b
            } else {
                0x99
            }
        }
        Neg => {
            if ty == Type::Float {
                0x8c
            } else {
                0x9a
            }
        }
        Ceil => {
            if ty == Type::Float {
                0x8d
            } else {
                0x9b
            }
        }
        Floor => {
            if ty == Type::Float {
                0x8e
            } else {
                0x9c
            }
        }
        FTrunc => {
            if ty == Type::Float {
                0x8f
            } else {
                0x9d
            }
        }
        Sqrt => {
            if ty == Type::Float {
                0x91
            } else {
                0x9f
            }
        }
        SExt32 => 0xac,
        ZExt32 => 0xad,
        FloatToDouble => 0xbb,
        DoubleToFloat => 0xb6,
        IToF => {
            if ty == Type::Int32 {
                0xb2
            } else {
                0xb4
            }
        }
        IToD => {
            if ty == Type::Int32 {
                0xb7
            } else {
                0xb9
            }
        }
        SExt8 => 0xc0,
        SExt16 => 0xc1,
        SExt8To64 => 0xc2,
        SExt16To64 => 0xc3,
        _ => return None,
    })
}

fn numeric(p: &mut Procedure, v: &mut Vec<ValueId>, n: u8, at: Origin) -> Option<ValueId> {
    let b = v.pop()?;
    let ty = p.value(b).ty();
    match n {
        0x45 | 0x50 => {
            let zero = if n == 0x45 {
                p.add_const32(at, 0)
            } else {
                p.add_const64(at, 0)
            };
            p.add_compare(Equal, at, b, zero)
        }
        0x67 | 0x79 => p.add_clz(at, b),
        0x68 | 0x7a => p.add_ctz(at, b),
        0x69 | 0x7b => p.add_popcount(at, b),
        0x8b | 0x99 => p.add_abs(at, b),
        0x8c | 0x9a => p.add_neg(at, b),
        0x8d | 0x9b => p.add_ceil(at, b),
        0x8e | 0x9c => p.add_floor(at, b),
        0x8f | 0x9d => p.add_ftrunc(at, b),
        0x91 | 0x9f => p.add_sqrt(at, b),
        0xa7 => p.add_trunc(at, b),
        // An unsigned i32 is a nonnegative i64, so the signed conversion of
        // its zero extension rounds as the unsigned one does.
        0xb3 => {
            let wide = p.add_zext32(at, b).ok()?;
            p.add_itof(at, wide)
        }
        0xb8 => {
            let wide = p.add_zext32(at, b).ok()?;
            p.add_itod(at, wide)
        }
        0xac => p.add_sext32(at, b),
        0xad => p.add_zext32(at, b),
        0xb2 | 0xb4 => p.add_itof(at, b),
        0xb7 | 0xb9 => p.add_itod(at, b),
        0xb6 => p.add_double_to_float(at, b),
        0xbb => p.add_float_to_double(at, b),
        0xbc..=0xbf => p.add_bitwise_cast(at, b),
        0xc0 => p.add_sext8(at, b),
        0xc1 => p.add_sext16(at, b),
        0xc2..=0xc4 => {
            let word = p.add_trunc(at, b).ok()?;
            match n {
                0xc2 => p.add_sext8_to64(at, word),
                0xc3 => p.add_sext16_to64(at, word),
                _ => p.add_sext32(at, word),
            }
        }
        _ => {
            let op = binary(ty)
                .into_iter()
                .find_map(|(start, ops)| ops.get(n.checked_sub(start)? as usize).copied())?;
            let a = v.pop()?;
            if matches!(op, Shl | SShr | ZShr | RotL | RotR) {
                let count = if ty == Type::Int64 {
                    p.add_trunc(at, b).ok()?
                } else {
                    b
                };
                p.add_shift(op, at, a, count)
            } else {
                p.add_binary(op, false, at, a, b)
            }
        }
    }
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_scalars_have_no_numeric_semantics() {
        for ty in [Type::Void, Type::Tuple(0)] {
            assert_eq!(semantics(Add, ty), None);
            assert_eq!(semantics(Clz, ty), None);
        }
    }
}
