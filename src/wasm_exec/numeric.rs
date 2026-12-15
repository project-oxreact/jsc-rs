// SPDX-License-Identifier: BSD-3-Clause
//! Numeric instruction semantics on raw 64-bit stack slots.
//!
//! A slot holds an `i32` or `f32` in its low 32 bits (the high bits are zero)
//! and an `i64` or `f64` in all 64. Floating point values are kept as bits so
//! that NaN payloads move through the stack untouched.

use super::Trap;

type Stack = Vec<u64>;

fn pop(stack: &mut Stack) -> Result<u64, Trap> {
    stack.pop().ok_or(Trap::Inconsistent)
}

fn f32_of(slot: u64) -> f32 {
    f32::from_bits(slot as u32)
}

fn f64_of(slot: u64) -> f64 {
    f64::from_bits(slot)
}

fn slot_f32(value: f32) -> u64 {
    u64::from(value.to_bits())
}

fn slot_f64(value: f64) -> u64 {
    value.to_bits()
}

fn flag(value: bool) -> u64 {
    u64::from(value)
}

/// Pops one slot and pushes `f` of it.
fn unary(stack: &mut Stack, f: impl FnOnce(u64) -> Result<u64, Trap>) -> Result<(), Trap> {
    let a = pop(stack)?;
    stack.push(f(a)?);
    Ok(())
}

/// Pops two slots and pushes `f(first, second)`.
fn binary(stack: &mut Stack, f: impl FnOnce(u64, u64) -> Result<u64, Trap>) -> Result<(), Trap> {
    let b = pop(stack)?;
    let a = pop(stack)?;
    stack.push(f(a, b)?);
    Ok(())
}

/// The NaN an x86 `addss` or `mulss` gives for a NaN operand: the first
/// operand's, quieted, else the second's. The compiler may swap the operands
/// of a plain `+` or `*`, and with them the payload that comes out; the
/// compiled tier's instruction keeps their order, and so must this.
fn first_nan32(a: f32, b: f32) -> Option<f32> {
    let quiet = |x: f32| f32::from_bits(x.to_bits() | 0x0040_0000);
    if a.is_nan() {
        Some(quiet(a))
    } else if b.is_nan() {
        Some(quiet(b))
    } else {
        None
    }
}

fn first_nan64(a: f64, b: f64) -> Option<f64> {
    let quiet = |x: f64| f64::from_bits(x.to_bits() | 0x0008_0000_0000_0000);
    if a.is_nan() {
        Some(quiet(a))
    } else if b.is_nan() {
        Some(quiet(b))
    } else {
        None
    }
}

fn add32(a: f32, b: f32) -> f32 {
    first_nan32(a, b).unwrap_or_else(|| a + b)
}

fn mul32(a: f32, b: f32) -> f32 {
    first_nan32(a, b).unwrap_or_else(|| a * b)
}

fn add64(a: f64, b: f64) -> f64 {
    first_nan64(a, b).unwrap_or_else(|| a + b)
}

fn mul64(a: f64, b: f64) -> f64 {
    first_nan64(a, b).unwrap_or_else(|| a * b)
}

fn min32(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        add32(a, b)
    } else if a == b {
        // Only zeros of opposite signs differ: the negative one wins.
        f32::from_bits(a.to_bits() | b.to_bits())
    } else if a < b {
        a
    } else {
        b
    }
}

fn max32(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        add32(a, b)
    } else if a == b {
        f32::from_bits(a.to_bits() & b.to_bits())
    } else if a > b {
        a
    } else {
        b
    }
}

fn min64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        add64(a, b)
    } else if a == b {
        f64::from_bits(a.to_bits() | b.to_bits())
    } else if a < b {
        a
    } else {
        b
    }
}

fn max64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        add64(a, b)
    } else if a == b {
        f64::from_bits(a.to_bits() & b.to_bits())
    } else if a > b {
        a
    } else {
        b
    }
}

fn div_s32(a: u64, b: u64) -> Result<u64, Trap> {
    let (a, b) = (a as u32 as i32, b as u32 as i32);
    if b == 0 {
        return Err(Trap::DivisionByZero);
    }
    if a == i32::MIN && b == -1 {
        return Err(Trap::IntegerOverflow);
    }
    Ok(u64::from((a / b) as u32))
}

fn div_u32(a: u64, b: u64) -> Result<u64, Trap> {
    match (a as u32).checked_div(b as u32) {
        Some(q) => Ok(u64::from(q)),
        None => Err(Trap::DivisionByZero),
    }
}

fn rem_s32(a: u64, b: u64) -> Result<u64, Trap> {
    let (a, b) = (a as u32 as i32, b as u32 as i32);
    if b == 0 {
        return Err(Trap::DivisionByZero);
    }
    Ok(u64::from(a.wrapping_rem(b) as u32))
}

fn rem_u32(a: u64, b: u64) -> Result<u64, Trap> {
    match (a as u32).checked_rem(b as u32) {
        Some(r) => Ok(u64::from(r)),
        None => Err(Trap::DivisionByZero),
    }
}

fn div_s64(a: u64, b: u64) -> Result<u64, Trap> {
    let (a, b) = (a as i64, b as i64);
    if b == 0 {
        return Err(Trap::DivisionByZero);
    }
    if a == i64::MIN && b == -1 {
        return Err(Trap::IntegerOverflow);
    }
    Ok((a / b) as u64)
}

fn div_u64(a: u64, b: u64) -> Result<u64, Trap> {
    a.checked_div(b).ok_or(Trap::DivisionByZero)
}

fn rem_s64(a: u64, b: u64) -> Result<u64, Trap> {
    let (a, b) = (a as i64, b as i64);
    if b == 0 {
        return Err(Trap::DivisionByZero);
    }
    Ok(a.wrapping_rem(b) as u64)
}

fn rem_u64(a: u64, b: u64) -> Result<u64, Trap> {
    a.checked_rem(b).ok_or(Trap::DivisionByZero)
}

// Truncations to integers: NaN and out-of-range values trap. The range checks
// are made on the truncated value, whose bounds are all exact in the source
// type.

fn trunc_i32_s(x: f64) -> Result<u64, Trap> {
    let t = x.trunc();
    if x.is_nan() || !(-2147483648.0..2147483648.0).contains(&t) {
        return Err(Trap::OutOfBoundsTrunc);
    }
    Ok(u64::from(t as i32 as u32))
}

fn trunc_i32_u(x: f64) -> Result<u64, Trap> {
    let t = x.trunc();
    if x.is_nan() || !(0.0..4294967296.0).contains(&t) {
        return Err(Trap::OutOfBoundsTrunc);
    }
    Ok(u64::from(t as u32))
}

fn trunc_i64_s(x: f64) -> Result<u64, Trap> {
    let t = x.trunc();
    if x.is_nan() || !(-9223372036854775808.0..9223372036854775808.0).contains(&t) {
        return Err(Trap::OutOfBoundsTrunc);
    }
    Ok(t as i64 as u64)
}

fn trunc_i64_u(x: f64) -> Result<u64, Trap> {
    let t = x.trunc();
    if x.is_nan() || !(0.0..18446744073709551616.0).contains(&t) {
        return Err(Trap::OutOfBoundsTrunc);
    }
    Ok(t as u64)
}

/// Runs the numeric instruction with opcode `op` (`0x45..=0xc4`) on the top of
/// `stack`.
pub(crate) fn execute(op: u8, stack: &mut Stack) -> Result<(), Trap> {
    match op {
        // i32 comparisons.
        0x45 => unary(stack, |a| Ok(flag(a as u32 == 0))),
        0x46 => binary(stack, |a, b| Ok(flag(a as u32 == b as u32))),
        0x47 => binary(stack, |a, b| Ok(flag(a as u32 != b as u32))),
        0x48 => binary(stack, |a, b| {
            Ok(flag((a as u32 as i32) < (b as u32 as i32)))
        }),
        0x49 => binary(stack, |a, b| Ok(flag((a as u32) < (b as u32)))),
        0x4a => binary(stack, |a, b| {
            Ok(flag((a as u32 as i32) > (b as u32 as i32)))
        }),
        0x4b => binary(stack, |a, b| Ok(flag((a as u32) > (b as u32)))),
        0x4c => binary(stack, |a, b| {
            Ok(flag((a as u32 as i32) <= (b as u32 as i32)))
        }),
        0x4d => binary(stack, |a, b| Ok(flag((a as u32) <= (b as u32)))),
        0x4e => binary(stack, |a, b| {
            Ok(flag((a as u32 as i32) >= (b as u32 as i32)))
        }),
        0x4f => binary(stack, |a, b| Ok(flag((a as u32) >= (b as u32)))),
        // i64 comparisons.
        0x50 => unary(stack, |a| Ok(flag(a == 0))),
        0x51 => binary(stack, |a, b| Ok(flag(a == b))),
        0x52 => binary(stack, |a, b| Ok(flag(a != b))),
        0x53 => binary(stack, |a, b| Ok(flag((a as i64) < (b as i64)))),
        0x54 => binary(stack, |a, b| Ok(flag(a < b))),
        0x55 => binary(stack, |a, b| Ok(flag((a as i64) > (b as i64)))),
        0x56 => binary(stack, |a, b| Ok(flag(a > b))),
        0x57 => binary(stack, |a, b| Ok(flag((a as i64) <= (b as i64)))),
        0x58 => binary(stack, |a, b| Ok(flag(a <= b))),
        0x59 => binary(stack, |a, b| Ok(flag((a as i64) >= (b as i64)))),
        0x5a => binary(stack, |a, b| Ok(flag(a >= b))),
        // f32 comparisons.
        0x5b => binary(stack, |a, b| Ok(flag(f32_of(a) == f32_of(b)))),
        0x5c => binary(stack, |a, b| Ok(flag(f32_of(a) != f32_of(b)))),
        0x5d => binary(stack, |a, b| Ok(flag(f32_of(a) < f32_of(b)))),
        0x5e => binary(stack, |a, b| Ok(flag(f32_of(a) > f32_of(b)))),
        0x5f => binary(stack, |a, b| Ok(flag(f32_of(a) <= f32_of(b)))),
        0x60 => binary(stack, |a, b| Ok(flag(f32_of(a) >= f32_of(b)))),
        // f64 comparisons.
        0x61 => binary(stack, |a, b| Ok(flag(f64_of(a) == f64_of(b)))),
        0x62 => binary(stack, |a, b| Ok(flag(f64_of(a) != f64_of(b)))),
        0x63 => binary(stack, |a, b| Ok(flag(f64_of(a) < f64_of(b)))),
        0x64 => binary(stack, |a, b| Ok(flag(f64_of(a) > f64_of(b)))),
        0x65 => binary(stack, |a, b| Ok(flag(f64_of(a) <= f64_of(b)))),
        0x66 => binary(stack, |a, b| Ok(flag(f64_of(a) >= f64_of(b)))),
        // i32 arithmetic.
        0x67 => unary(stack, |a| Ok(u64::from((a as u32).leading_zeros()))),
        0x68 => unary(stack, |a| Ok(u64::from((a as u32).trailing_zeros()))),
        0x69 => unary(stack, |a| Ok(u64::from((a as u32).count_ones()))),
        0x6a => binary(stack, |a, b| {
            Ok(u64::from((a as u32).wrapping_add(b as u32)))
        }),
        0x6b => binary(stack, |a, b| {
            Ok(u64::from((a as u32).wrapping_sub(b as u32)))
        }),
        0x6c => binary(stack, |a, b| {
            Ok(u64::from((a as u32).wrapping_mul(b as u32)))
        }),
        0x6d => binary(stack, div_s32),
        0x6e => binary(stack, div_u32),
        0x6f => binary(stack, rem_s32),
        0x70 => binary(stack, rem_u32),
        0x71 => binary(stack, |a, b| Ok(u64::from(a as u32 & b as u32))),
        0x72 => binary(stack, |a, b| Ok(u64::from(a as u32 | b as u32))),
        0x73 => binary(stack, |a, b| Ok(u64::from(a as u32 ^ b as u32))),
        0x74 => binary(stack, |a, b| {
            Ok(u64::from((a as u32).wrapping_shl(b as u32)))
        }),
        0x75 => binary(stack, |a, b| {
            Ok(u64::from(((a as u32 as i32).wrapping_shr(b as u32)) as u32))
        }),
        0x76 => binary(stack, |a, b| {
            Ok(u64::from((a as u32).wrapping_shr(b as u32)))
        }),
        0x77 => binary(stack, |a, b| {
            Ok(u64::from((a as u32).rotate_left(b as u32 & 31)))
        }),
        0x78 => binary(stack, |a, b| {
            Ok(u64::from((a as u32).rotate_right(b as u32 & 31)))
        }),
        // i64 arithmetic.
        0x79 => unary(stack, |a| Ok(u64::from(a.leading_zeros()))),
        0x7a => unary(stack, |a| Ok(u64::from(a.trailing_zeros()))),
        0x7b => unary(stack, |a| Ok(u64::from(a.count_ones()))),
        0x7c => binary(stack, |a, b| Ok(a.wrapping_add(b))),
        0x7d => binary(stack, |a, b| Ok(a.wrapping_sub(b))),
        0x7e => binary(stack, |a, b| Ok(a.wrapping_mul(b))),
        0x7f => binary(stack, div_s64),
        0x80 => binary(stack, div_u64),
        0x81 => binary(stack, rem_s64),
        0x82 => binary(stack, rem_u64),
        0x83 => binary(stack, |a, b| Ok(a & b)),
        0x84 => binary(stack, |a, b| Ok(a | b)),
        0x85 => binary(stack, |a, b| Ok(a ^ b)),
        0x86 => binary(stack, |a, b| Ok(a.wrapping_shl(b as u32))),
        0x87 => binary(stack, |a, b| Ok((a as i64).wrapping_shr(b as u32) as u64)),
        0x88 => binary(stack, |a, b| Ok(a.wrapping_shr(b as u32))),
        0x89 => binary(stack, |a, b| Ok(a.rotate_left(b as u32 & 63))),
        0x8a => binary(stack, |a, b| Ok(a.rotate_right(b as u32 & 63))),
        // f32 arithmetic.
        0x8b => unary(stack, |a| Ok(a & 0x7fff_ffff)),
        0x8c => unary(stack, |a| Ok(a ^ 0x8000_0000)),
        0x8d => unary(stack, |a| Ok(slot_f32(f32_of(a).ceil()))),
        0x8e => unary(stack, |a| Ok(slot_f32(f32_of(a).floor()))),
        0x8f => unary(stack, |a| Ok(slot_f32(f32_of(a).trunc()))),
        0x90 => unary(stack, |a| Ok(slot_f32(f32_of(a).round_ties_even()))),
        0x91 => unary(stack, |a| Ok(slot_f32(f32_of(a).sqrt()))),
        0x92 => binary(stack, |a, b| Ok(slot_f32(add32(f32_of(a), f32_of(b))))),
        0x93 => binary(stack, |a, b| Ok(slot_f32(f32_of(a) - f32_of(b)))),
        0x94 => binary(stack, |a, b| Ok(slot_f32(mul32(f32_of(a), f32_of(b))))),
        0x95 => binary(stack, |a, b| Ok(slot_f32(f32_of(a) / f32_of(b)))),
        0x96 => binary(stack, |a, b| Ok(slot_f32(min32(f32_of(a), f32_of(b))))),
        0x97 => binary(stack, |a, b| Ok(slot_f32(max32(f32_of(a), f32_of(b))))),
        0x98 => binary(stack, |a, b| Ok((a & 0x7fff_ffff) | (b & 0x8000_0000))),
        // f64 arithmetic.
        0x99 => unary(stack, |a| Ok(a & 0x7fff_ffff_ffff_ffff)),
        0x9a => unary(stack, |a| Ok(a ^ 0x8000_0000_0000_0000)),
        0x9b => unary(stack, |a| Ok(slot_f64(f64_of(a).ceil()))),
        0x9c => unary(stack, |a| Ok(slot_f64(f64_of(a).floor()))),
        0x9d => unary(stack, |a| Ok(slot_f64(f64_of(a).trunc()))),
        0x9e => unary(stack, |a| Ok(slot_f64(f64_of(a).round_ties_even()))),
        0x9f => unary(stack, |a| Ok(slot_f64(f64_of(a).sqrt()))),
        0xa0 => binary(stack, |a, b| Ok(slot_f64(add64(f64_of(a), f64_of(b))))),
        0xa1 => binary(stack, |a, b| Ok(slot_f64(f64_of(a) - f64_of(b)))),
        0xa2 => binary(stack, |a, b| Ok(slot_f64(mul64(f64_of(a), f64_of(b))))),
        0xa3 => binary(stack, |a, b| Ok(slot_f64(f64_of(a) / f64_of(b)))),
        0xa4 => binary(stack, |a, b| Ok(slot_f64(min64(f64_of(a), f64_of(b))))),
        0xa5 => binary(stack, |a, b| Ok(slot_f64(max64(f64_of(a), f64_of(b))))),
        0xa6 => binary(stack, |a, b| {
            Ok((a & 0x7fff_ffff_ffff_ffff) | (b & 0x8000_0000_0000_0000))
        }),
        // Conversions.
        0xa7 => unary(stack, |a| Ok(u64::from(a as u32))),
        0xa8 => unary(stack, |a| trunc_i32_s(f64::from(f32_of(a)))),
        0xa9 => unary(stack, |a| trunc_i32_u(f64::from(f32_of(a)))),
        0xaa => unary(stack, |a| trunc_i32_s(f64_of(a))),
        0xab => unary(stack, |a| trunc_i32_u(f64_of(a))),
        0xac => unary(stack, |a| Ok(i64::from(a as u32 as i32) as u64)),
        0xad => unary(stack, |a| Ok(u64::from(a as u32))),
        0xae => unary(stack, |a| trunc_i64_s(f64::from(f32_of(a)))),
        0xaf => unary(stack, |a| trunc_i64_u(f64::from(f32_of(a)))),
        0xb0 => unary(stack, |a| trunc_i64_s(f64_of(a))),
        0xb1 => unary(stack, |a| trunc_i64_u(f64_of(a))),
        0xb2 => unary(stack, |a| Ok(slot_f32(a as u32 as i32 as f32))),
        0xb3 => unary(stack, |a| Ok(slot_f32(a as u32 as f32))),
        0xb4 => unary(stack, |a| Ok(slot_f32(a as i64 as f32))),
        0xb5 => unary(stack, |a| Ok(slot_f32(a as f32))),
        0xb6 => unary(stack, |a| Ok(slot_f32(f64_of(a) as f32))),
        0xb7 => unary(stack, |a| Ok(slot_f64(f64::from(a as u32 as i32)))),
        0xb8 => unary(stack, |a| Ok(slot_f64(f64::from(a as u32)))),
        0xb9 => unary(stack, |a| Ok(slot_f64(a as i64 as f64))),
        0xba => unary(stack, |a| Ok(slot_f64(a as f64))),
        0xbb => unary(stack, |a| Ok(slot_f64(f64::from(f32_of(a))))),
        // The reinterpretations do not change the bits.
        0xbc..=0xbf => Ok(()),
        // Sign extensions.
        0xc0 => unary(stack, |a| Ok(u64::from(a as u8 as i8 as i32 as u32))),
        0xc1 => unary(stack, |a| Ok(u64::from(a as u16 as i16 as i32 as u32))),
        0xc2 => unary(stack, |a| Ok(a as u8 as i8 as i64 as u64)),
        0xc3 => unary(stack, |a| Ok(a as u16 as i16 as i64 as u64)),
        0xc4 => unary(stack, |a| Ok(a as u32 as i32 as i64 as u64)),
        _ => Err(Trap::Inconsistent),
    }
}

/// Runs the saturating truncation `0xfc op` (`0..=7`) on the top of `stack`.
/// Rust's float to integer `as` casts saturate and map NaN to zero, which is
/// what these instructions specify.
pub(super) fn truncate_saturating(op: u8, stack: &mut Stack) -> Result<(), Trap> {
    match op {
        0 => unary(stack, |a| Ok(u64::from(f32_of(a) as i32 as u32))),
        1 => unary(stack, |a| Ok(u64::from(f32_of(a) as u32))),
        2 => unary(stack, |a| Ok(u64::from(f64_of(a) as i32 as u32))),
        3 => unary(stack, |a| Ok(u64::from(f64_of(a) as u32))),
        4 => unary(stack, |a| Ok(f32_of(a) as i64 as u64)),
        5 => unary(stack, |a| Ok(f32_of(a) as u64)),
        6 => unary(stack, |a| Ok(f64_of(a) as i64 as u64)),
        7 => unary(stack, |a| Ok(f64_of(a) as u64)),
        _ => Err(Trap::Inconsistent),
    }
}

/// How many operands the numeric opcode `op` pops: 1, 2, or `None` when it is
/// not a numeric opcode. The result count is always one.
pub(super) fn operands(op: u8) -> Option<u32> {
    match op {
        0x45 | 0x50 | 0x67..=0x69 | 0x79..=0x7b | 0x8b..=0x91 | 0x99..=0x9f | 0xa7..=0xc4 => {
            Some(1)
        }
        0x46..=0x4f | 0x51..=0x66 | 0x6a..=0x78 | 0x7c..=0x8a | 0x92..=0x98 | 0xa0..=0xa6 => {
            Some(2)
        }
        _ => None,
    }
}
/// `i64.add128` (19), `i64.sub128`, `i64.mul_wide_s` and `i64.mul_wide_u`
/// (22). A 128-bit value is its low half, then its high half.
pub(super) fn wide(op: u8, stack: &mut Vec<u64>) -> Result<(), Trap> {
    let result = if op < 21 {
        let (high, low) = (pop(stack)?, pop(stack)?);
        let right = u128::from(low) | u128::from(high) << 64;
        let (high, low) = (pop(stack)?, pop(stack)?);
        let left = u128::from(low) | u128::from(high) << 64;
        if op == 19 {
            left.wrapping_add(right)
        } else {
            left.wrapping_sub(right)
        }
    } else {
        let (right, left) = (pop(stack)?, pop(stack)?);
        if op == 21 {
            // Two 64-bit factors cannot overflow 128 bits.
            i128::from(left as i64).wrapping_mul(i128::from(right as i64)) as u128
        } else {
            u128::from(left).wrapping_mul(u128::from(right))
        }
    };
    stack.push(result as u64);
    stack.push((result >> 64) as u64);
    Ok(())
}
