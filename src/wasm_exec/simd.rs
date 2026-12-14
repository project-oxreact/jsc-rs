// SPDX-License-Identifier: BSD-3-Clause
//! Lane semantics of the `0xfd` instructions. A `v128` is two operand slots,
//! low half first, and lane 0 is its least significant bytes.
//!
//! Float results are spelled out rather than left to the host where the host
//! may choose: a NaN operand is passed on quieted, the left one first, and an
//! invalid operation gives the x86 default NaN. `min`, `max` and the relaxed
//! instructions, whose results the specification leaves open, follow the
//! x86-64 instruction sequences of `InPlaceInterpreter64.asm` in WebKit
//! revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b. The pinned engine's
//! optimizing tiers make other choices for some relaxed instructions.

use super::Trap;

trait Lane: Copy {
    const SIZE: usize;
    fn read(bytes: &[u8]) -> Self;
    fn write(self, bytes: &mut [u8]);
}

macro_rules! lane {
    ($($ty:ty)*) => {$(
        impl Lane for $ty {
            const SIZE: usize = size_of::<$ty>();
            fn read(bytes: &[u8]) -> Self {
                let mut raw = [0; size_of::<$ty>()];
                raw.copy_from_slice(bytes);
                <$ty>::from_le_bytes(raw)
            }
            fn write(self, bytes: &mut [u8]) {
                bytes.copy_from_slice(&self.to_le_bytes());
            }
        }
    )*};
}
lane!(u8 i8 u16 i16 u32 i32 u64 i64 f32 f64);

fn split<T: Lane + Default, const N: usize>(value: u128) -> [T; N] {
    debug_assert_eq!(N * T::SIZE, 16);
    let bytes = value.to_le_bytes();
    let mut lanes = [T::default(); N];
    for (lane, chunk) in lanes.iter_mut().zip(bytes.chunks(T::SIZE)) {
        *lane = T::read(chunk);
    }
    lanes
}

fn join<T: Lane, const N: usize>(lanes: [T; N]) -> u128 {
    debug_assert_eq!(N * T::SIZE, 16);
    let mut bytes = [0; 16];
    for (lane, chunk) in lanes.into_iter().zip(bytes.chunks_mut(T::SIZE)) {
        lane.write(chunk);
    }
    u128::from_le_bytes(bytes)
}

fn map<T: Lane + Default, U: Lane, const N: usize>(a: u128, f: impl Fn(T) -> U) -> u128 {
    join(split::<T, N>(a).map(f))
}

fn zip<T: Lane + Default, U: Lane + Default, const N: usize>(
    a: u128,
    b: u128,
    f: impl Fn(T, T) -> U,
) -> u128 {
    let (a, b) = (split::<T, N>(a), split::<T, N>(b));
    let mut out = [U::default(); N];
    for i in 0..N {
        out[i] = f(a[i], b[i]);
    }
    join(out)
}

macro_rules! mask {
    ($name:ident, $ty:ty, $out:ty, $n:literal) => {
        fn $name(a: u128, b: u128, f: impl Fn($ty, $ty) -> bool) -> u128 {
            zip::<$ty, $out, $n>(a, b, |x, y| if f(x, y) { <$out>::MAX } else { 0 })
        }
    };
}
mask!(mask_u8, u8, u8, 16);
mask!(mask_i8, i8, u8, 16);
mask!(mask_u16, u16, u16, 8);
mask!(mask_i16, i16, u16, 8);
mask!(mask_u32, u32, u32, 4);
mask!(mask_i32, i32, u32, 4);
mask!(mask_i64, i64, u64, 2);
mask!(mask_u64, u64, u64, 2);
mask!(mask_f32, f32, u32, 4);
mask!(mask_f64, f64, u64, 2);

macro_rules! float {
    ($module:ident, $ty:ty, $quiet:literal, $default:literal, $payload:literal) => {
        mod $module {
            pub(super) fn quiet(x: $ty) -> $ty {
                <$ty>::from_bits(x.to_bits() | $quiet)
            }
            /// The result of a unary operation on `x` that rounds or rotates.
            pub(super) fn unary(x: $ty, f: impl Fn($ty) -> $ty) -> $ty {
                if x.is_nan() {
                    return quiet(x);
                }
                canonical(f(x))
            }
            fn canonical(x: $ty) -> $ty {
                if x.is_nan() {
                    <$ty>::from_bits($default)
                } else {
                    x
                }
            }
            pub(super) fn binary(a: $ty, b: $ty, f: impl Fn($ty, $ty) -> $ty) -> $ty {
                if a.is_nan() {
                    quiet(a)
                } else if b.is_nan() {
                    quiet(b)
                } else {
                    canonical(f(a, b))
                }
            }
            /// `minps`/`minpd`: the second operand unless the first is less.
            pub(super) fn lesser(a: $ty, b: $ty) -> $ty {
                if a < b { a } else { b }
            }
            /// `maxps`/`maxpd`.
            pub(super) fn greater(a: $ty, b: $ty) -> $ty {
                if a > b { a } else { b }
            }
            /// Both orders of `minps` ORed together; any NaN is the default.
            pub(super) fn min(a: $ty, b: $ty) -> $ty {
                let (x, y) = (lesser(a, b), lesser(b, a));
                let either = <$ty>::from_bits(x.to_bits() | y.to_bits());
                if y.is_nan() || either.is_nan() {
                    <$ty>::from_bits($default)
                } else {
                    either
                }
            }
            /// Both orders of `maxps`, their difference subtracted back out;
            /// a NaN keeps its sign and loses its payload.
            pub(super) fn max(a: $ty, b: $ty) -> $ty {
                let (x, y) = (greater(a, b), greater(b, a));
                let differ = <$ty>::from_bits(x.to_bits() ^ y.to_bits());
                let either = <$ty>::from_bits(x.to_bits() | differ.to_bits());
                let result = binary(either, differ, |p, q| p - q);
                if differ.is_nan() || result.is_nan() {
                    <$ty>::from_bits(result.to_bits() & !$payload)
                } else {
                    result
                }
            }
        }
    };
}
float!(single, f32, 0x0040_0000, 0xffc0_0000, 0x003f_ffff);
float!(
    double,
    f64,
    0x0008_0000_0000_0000,
    0xfff8_0000_0000_0000,
    0x0007_ffff_ffff_ffff
);

fn saturate_i8(x: i32) -> i8 {
    x.clamp(i8::MIN.into(), i8::MAX.into()) as i8
}

fn saturate_u8(x: i32) -> u8 {
    x.clamp(0, u8::MAX.into()) as u8
}

fn saturate_i16(x: i32) -> i16 {
    x.clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

fn saturate_u16(x: i32) -> u16 {
    x.clamp(0, u16::MAX.into()) as u16
}

/// Widens half of the `N * 2` narrow lanes of `a`, the upper half when `high`.
fn widen<T: Lane + Default, U: Lane + Default, const M: usize, const N: usize>(
    a: u128,
    high: bool,
    f: impl Fn(T) -> U,
) -> [U; N] {
    let lanes = split::<T, M>(a);
    let base = if high { N } else { 0 };
    let mut out = [U::default(); N];
    for i in 0..N {
        out[i] = f(lanes[base + i]);
    }
    out
}

/// Adds the products of adjacent lane pairs.
fn pairs<T: Lane + Default, U: Lane + Default, const M: usize, const N: usize>(
    a: u128,
    b: u128,
    f: impl Fn(T, T, T, T) -> U,
) -> u128 {
    let (a, b) = (split::<T, M>(a), split::<T, M>(b));
    let mut out = [U::default(); N];
    for i in 0..N {
        out[i] = f(a[2 * i], a[2 * i + 1], b[2 * i], b[2 * i + 1]);
    }
    join(out)
}

/// The two-bytes-to-word products of `pmaddubsw`: the first operand is read
/// as signed and the second as unsigned, and each sum saturates.
fn relaxed_dot(a: u128, b: u128) -> u128 {
    let (a, b) = (split::<i8, 16>(a), split::<u8, 16>(b));
    let mut out = [0i16; 8];
    let product = |j: usize| i32::from(a[j]) * i32::from(b[j]);
    for (i, word) in out.iter_mut().enumerate() {
        *word = saturate_i16(product(2 * i) + product(2 * i + 1));
    }
    join(out)
}

fn swizzle(a: u128, b: u128, pick: impl Fn(u8) -> Option<usize>) -> u128 {
    let a = a.to_le_bytes();
    u128::from_le_bytes(b.to_le_bytes().map(|index| pick(index).map_or(0, |i| a[i])))
}

pub(super) fn shuffle(a: u128, b: u128, lanes: u128) -> u128 {
    let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
    u128::from_le_bytes(lanes.to_le_bytes().map(|index| {
        let index = usize::from(index & 31);
        if index < 16 { a[index] } else { b[index - 16] }
    }))
}

pub(super) fn unary(op: u16, a: u128) -> Option<u128> {
    Some(match op {
        0x4d => !a,
        // demote_f64x2_zero, promote_low_f32x4
        0x5e => {
            let [x, y] = split::<f64, 2>(a);
            let narrow = |x: f64| {
                if x.is_nan() {
                    double::quiet(x) as f32
                } else {
                    x as f32
                }
            };
            join([narrow(x), narrow(y), 0.0, 0.0])
        }
        0x5f => join(widen::<f32, f64, 4, 2>(a, false, |x| {
            if x.is_nan() {
                f64::from(single::quiet(x))
            } else {
                f64::from(x)
            }
        })),
        0x60 => map::<i8, i8, 16>(a, i8::wrapping_abs),
        0x61 => map::<i8, i8, 16>(a, i8::wrapping_neg),
        0x62 => map::<u8, u8, 16>(a, |x| x.count_ones() as u8),
        0x67 => map::<f32, f32, 4>(a, |x| single::unary(x, f32::ceil)),
        0x68 => map::<f32, f32, 4>(a, |x| single::unary(x, f32::floor)),
        0x69 => map::<f32, f32, 4>(a, |x| single::unary(x, f32::trunc)),
        0x6a => map::<f32, f32, 4>(a, |x| single::unary(x, f32::round_ties_even)),
        0x74 => map::<f64, f64, 2>(a, |x| double::unary(x, f64::ceil)),
        0x75 => map::<f64, f64, 2>(a, |x| double::unary(x, f64::floor)),
        0x7a => map::<f64, f64, 2>(a, |x| double::unary(x, f64::trunc)),
        0x94 => map::<f64, f64, 2>(a, |x| double::unary(x, f64::round_ties_even)),
        0x7c => pairs::<i8, i16, 16, 8>(a, 0, |x, y, _, _| i16::from(x) + i16::from(y)),
        0x7d => pairs::<u8, u16, 16, 8>(a, 0, |x, y, _, _| u16::from(x) + u16::from(y)),
        0x7e => pairs::<i16, i32, 8, 4>(a, 0, |x, y, _, _| i32::from(x) + i32::from(y)),
        0x7f => pairs::<u16, u32, 8, 4>(a, 0, |x, y, _, _| u32::from(x) + u32::from(y)),
        0x80 => map::<i16, i16, 8>(a, i16::wrapping_abs),
        0x81 => map::<i16, i16, 8>(a, i16::wrapping_neg),
        0x87 | 0x88 => join(widen::<i8, i16, 16, 8>(a, op == 0x88, i16::from)),
        0x89 | 0x8a => join(widen::<u8, u16, 16, 8>(a, op == 0x8a, u16::from)),
        0xa0 => map::<i32, i32, 4>(a, i32::wrapping_abs),
        0xa1 => map::<i32, i32, 4>(a, i32::wrapping_neg),
        0xa7 | 0xa8 => join(widen::<i16, i32, 8, 4>(a, op == 0xa8, i32::from)),
        0xa9 | 0xaa => join(widen::<u16, u32, 8, 4>(a, op == 0xaa, u32::from)),
        0xc0 => map::<i64, i64, 2>(a, i64::wrapping_abs),
        0xc1 => map::<i64, i64, 2>(a, i64::wrapping_neg),
        0xc7 | 0xc8 => join(widen::<i32, i64, 4, 2>(a, op == 0xc8, i64::from)),
        0xc9 | 0xca => join(widen::<u32, u64, 4, 2>(a, op == 0xca, u64::from)),
        0xe0 => map::<u32, u32, 4>(a, |x| x & 0x7fff_ffff),
        0xe1 => map::<u32, u32, 4>(a, |x| x ^ 0x8000_0000),
        0xe3 => map::<f32, f32, 4>(a, |x| single::unary(x, f32::sqrt)),
        0xec => map::<u64, u64, 2>(a, |x| x & (u64::MAX >> 1)),
        0xed => map::<u64, u64, 2>(a, |x| x ^ (1 << 63)),
        0xef => map::<f64, f64, 2>(a, |x| double::unary(x, f64::sqrt)),
        // Saturating truncations: NaN is zero.
        0xf8 => map::<f32, i32, 4>(a, |x| x as i32),
        0xf9 => map::<f32, u32, 4>(a, |x| x as u32),
        0xfa => map::<i32, f32, 4>(a, |x| x as f32),
        0xfb => map::<u32, f32, 4>(a, |x| x as f32),
        0xfc => {
            let [x, y] = split::<f64, 2>(a);
            join([x as i32, y as i32, 0, 0])
        }
        0xfd => {
            let [x, y] = split::<f64, 2>(a);
            join([x as u32, y as u32, 0, 0])
        }
        0xfe => join(widen::<i32, f64, 4, 2>(a, false, f64::from)),
        0xff => join(widen::<u32, f64, 4, 2>(a, false, f64::from)),
        // Relaxed truncations.
        0x101 => map::<f32, i32, 4>(a, |x| cvtt(x.into())),
        // `cvttps2dq` is signed: a second conversion of `x - 2^31`, clamped
        // to be positive, supplies the upper half of the range.
        0x102 => map::<f32, u32, 4>(a, |x| {
            let upper = cvtt((x - 2_147_483_648.0).into()).max(0);
            cvtt(x.into()).wrapping_add(upper) as u32
        }),
        0x103 => {
            let [x, y] = split::<f64, 2>(a);
            join([cvtt(x), cvtt(y), 0, 0])
        }
        // Adding 2^52 leaves the integer part in the low bits of the double.
        0x104 => {
            let [x, y] = split::<f64, 2>(a);
            let low = |x: f64| {
                let x = double::greater(x, 0.0).trunc();
                (x + 4_503_599_627_370_496.0).to_bits() as u32
            };
            join([low(x), low(y), 0, 0])
        }
        _ => return None,
    })
}

/// `cvttps2dq` and `cvttpd2dq`: anything out of range, NaN included, is the
/// minimum.
fn cvtt(x: f64) -> i32 {
    let x = x.trunc();
    if (-2_147_483_648.0..2_147_483_648.0).contains(&x) {
        x as i32
    } else {
        i32::MIN
    }
}

pub(super) fn binary(op: u16, a: u128, b: u128) -> Option<u128> {
    Some(match op {
        0x0e => swizzle(a, b, |i| (i < 16).then_some(usize::from(i))),
        0x23 => mask_u8(a, b, |x, y| x == y),
        0x24 => mask_u8(a, b, |x, y| x != y),
        0x25 => mask_i8(a, b, |x, y| x < y),
        0x26 => mask_u8(a, b, |x, y| x < y),
        0x27 => mask_i8(a, b, |x, y| x > y),
        0x28 => mask_u8(a, b, |x, y| x > y),
        0x29 => mask_i8(a, b, |x, y| x <= y),
        0x2a => mask_u8(a, b, |x, y| x <= y),
        0x2b => mask_i8(a, b, |x, y| x >= y),
        0x2c => mask_u8(a, b, |x, y| x >= y),
        0x2d => mask_u16(a, b, |x, y| x == y),
        0x2e => mask_u16(a, b, |x, y| x != y),
        0x2f => mask_i16(a, b, |x, y| x < y),
        0x30 => mask_u16(a, b, |x, y| x < y),
        0x31 => mask_i16(a, b, |x, y| x > y),
        0x32 => mask_u16(a, b, |x, y| x > y),
        0x33 => mask_i16(a, b, |x, y| x <= y),
        0x34 => mask_u16(a, b, |x, y| x <= y),
        0x35 => mask_i16(a, b, |x, y| x >= y),
        0x36 => mask_u16(a, b, |x, y| x >= y),
        0x37 => mask_u32(a, b, |x, y| x == y),
        0x38 => mask_u32(a, b, |x, y| x != y),
        0x39 => mask_i32(a, b, |x, y| x < y),
        0x3a => mask_u32(a, b, |x, y| x < y),
        0x3b => mask_i32(a, b, |x, y| x > y),
        0x3c => mask_u32(a, b, |x, y| x > y),
        0x3d => mask_i32(a, b, |x, y| x <= y),
        0x3e => mask_u32(a, b, |x, y| x <= y),
        0x3f => mask_i32(a, b, |x, y| x >= y),
        0x40 => mask_u32(a, b, |x, y| x >= y),
        0x41 => mask_f32(a, b, |x, y| x == y),
        0x42 => mask_f32(a, b, |x, y| x != y),
        0x43 => mask_f32(a, b, |x, y| x < y),
        0x44 => mask_f32(a, b, |x, y| x > y),
        0x45 => mask_f32(a, b, |x, y| x <= y),
        0x46 => mask_f32(a, b, |x, y| x >= y),
        0x47 => mask_f64(a, b, |x, y| x == y),
        0x48 => mask_f64(a, b, |x, y| x != y),
        0x49 => mask_f64(a, b, |x, y| x < y),
        0x4a => mask_f64(a, b, |x, y| x > y),
        0x4b => mask_f64(a, b, |x, y| x <= y),
        0x4c => mask_f64(a, b, |x, y| x >= y),
        0x4e => a & b,
        0x4f => a & !b,
        0x50 => a | b,
        0x51 => a ^ b,
        0x65 | 0x66 => {
            let (a, b) = (split::<i16, 8>(a), split::<i16, 8>(b));
            let mut out = [0u8; 16];
            for (i, &x) in a.iter().chain(&b).enumerate() {
                out[i] = if op == 0x65 {
                    saturate_i8(x.into()) as u8
                } else {
                    saturate_u8(x.into())
                };
            }
            join(out)
        }
        0x85 | 0x86 => {
            let (a, b) = (split::<i32, 4>(a), split::<i32, 4>(b));
            let mut out = [0u16; 8];
            for (i, &x) in a.iter().chain(&b).enumerate() {
                out[i] = if op == 0x85 {
                    saturate_i16(x) as u16
                } else {
                    saturate_u16(x)
                };
            }
            join(out)
        }
        0x6e => zip::<u8, u8, 16>(a, b, u8::wrapping_add),
        0x6f => zip::<i8, i8, 16>(a, b, i8::saturating_add),
        0x70 => zip::<u8, u8, 16>(a, b, u8::saturating_add),
        0x71 => zip::<u8, u8, 16>(a, b, u8::wrapping_sub),
        0x72 => zip::<i8, i8, 16>(a, b, i8::saturating_sub),
        0x73 => zip::<u8, u8, 16>(a, b, u8::saturating_sub),
        0x76 => zip::<i8, i8, 16>(a, b, Ord::min),
        0x77 => zip::<u8, u8, 16>(a, b, Ord::min),
        0x78 => zip::<i8, i8, 16>(a, b, Ord::max),
        0x79 => zip::<u8, u8, 16>(a, b, Ord::max),
        0x7b => zip::<u8, u8, 16>(a, b, |x, y| ((u16::from(x) + u16::from(y) + 1) >> 1) as u8),
        // q15mulr_sat_s and its relaxed form, which wraps like `pmulhrsw`.
        0x82 => zip::<i16, i16, 8>(a, b, |x, y| {
            saturate_i16((i32::from(x) * i32::from(y) + 0x4000) >> 15)
        }),
        0x111 => zip::<i16, i16, 8>(a, b, |x, y| {
            ((i32::from(x) * i32::from(y) + 0x4000) >> 15) as i16
        }),
        0x8e => zip::<u16, u16, 8>(a, b, u16::wrapping_add),
        0x8f => zip::<i16, i16, 8>(a, b, i16::saturating_add),
        0x90 => zip::<u16, u16, 8>(a, b, u16::saturating_add),
        0x91 => zip::<u16, u16, 8>(a, b, u16::wrapping_sub),
        0x92 => zip::<i16, i16, 8>(a, b, i16::saturating_sub),
        0x93 => zip::<u16, u16, 8>(a, b, u16::saturating_sub),
        0x95 => zip::<u16, u16, 8>(a, b, u16::wrapping_mul),
        0x96 => zip::<i16, i16, 8>(a, b, Ord::min),
        0x97 => zip::<u16, u16, 8>(a, b, Ord::min),
        0x98 => zip::<i16, i16, 8>(a, b, Ord::max),
        0x99 => zip::<u16, u16, 8>(a, b, Ord::max),
        0x9b => zip::<u16, u16, 8>(a, b, |x, y| ((u32::from(x) + u32::from(y) + 1) >> 1) as u16),
        0x9c..=0x9f => {
            let high = op & 1 != 0;
            if op < 0x9e {
                zip::<i16, i16, 8>(
                    join(widen::<i8, i16, 16, 8>(a, high, i16::from)),
                    join(widen::<i8, i16, 16, 8>(b, high, i16::from)),
                    i16::wrapping_mul,
                )
            } else {
                zip::<u16, u16, 8>(
                    join(widen::<u8, u16, 16, 8>(a, high, u16::from)),
                    join(widen::<u8, u16, 16, 8>(b, high, u16::from)),
                    u16::wrapping_mul,
                )
            }
        }
        0xae => zip::<u32, u32, 4>(a, b, u32::wrapping_add),
        0xb1 => zip::<u32, u32, 4>(a, b, u32::wrapping_sub),
        0xb5 => zip::<u32, u32, 4>(a, b, u32::wrapping_mul),
        0xb6 => zip::<i32, i32, 4>(a, b, Ord::min),
        0xb7 => zip::<u32, u32, 4>(a, b, Ord::min),
        0xb8 => zip::<i32, i32, 4>(a, b, Ord::max),
        0xb9 => zip::<u32, u32, 4>(a, b, Ord::max),
        0xba => pairs::<i16, i32, 8, 4>(a, b, |x0, x1, y0, y1| {
            (i32::from(x0) * i32::from(y0)).wrapping_add(i32::from(x1) * i32::from(y1))
        }),
        0xbc..=0xbf => {
            let high = op & 1 != 0;
            if op < 0xbe {
                zip::<i32, i32, 4>(
                    join(widen::<i16, i32, 8, 4>(a, high, i32::from)),
                    join(widen::<i16, i32, 8, 4>(b, high, i32::from)),
                    i32::wrapping_mul,
                )
            } else {
                zip::<u32, u32, 4>(
                    join(widen::<u16, u32, 8, 4>(a, high, u32::from)),
                    join(widen::<u16, u32, 8, 4>(b, high, u32::from)),
                    u32::wrapping_mul,
                )
            }
        }
        0xce => zip::<u64, u64, 2>(a, b, u64::wrapping_add),
        0xd1 => zip::<u64, u64, 2>(a, b, u64::wrapping_sub),
        0xd5 => zip::<u64, u64, 2>(a, b, u64::wrapping_mul),
        0xd6 => mask_u64(a, b, |x, y| x == y),
        0xd7 => mask_u64(a, b, |x, y| x != y),
        0xd8 => mask_i64(a, b, |x, y| x < y),
        0xd9 => mask_i64(a, b, |x, y| x > y),
        0xda => mask_i64(a, b, |x, y| x <= y),
        0xdb => mask_i64(a, b, |x, y| x >= y),
        0xdc..=0xdf => {
            let high = op & 1 != 0;
            if op < 0xde {
                zip::<i64, i64, 2>(
                    join(widen::<i32, i64, 4, 2>(a, high, i64::from)),
                    join(widen::<i32, i64, 4, 2>(b, high, i64::from)),
                    i64::wrapping_mul,
                )
            } else {
                zip::<u64, u64, 2>(
                    join(widen::<u32, u64, 4, 2>(a, high, u64::from)),
                    join(widen::<u32, u64, 4, 2>(b, high, u64::from)),
                    u64::wrapping_mul,
                )
            }
        }
        0xe4 => zip::<f32, f32, 4>(a, b, |x, y| single::binary(x, y, |x, y| x + y)),
        0xe5 => zip::<f32, f32, 4>(a, b, |x, y| single::binary(x, y, |x, y| x - y)),
        0xe6 => zip::<f32, f32, 4>(a, b, |x, y| single::binary(x, y, |x, y| x * y)),
        0xe7 => zip::<f32, f32, 4>(a, b, |x, y| single::binary(x, y, |x, y| x / y)),
        0xe8 => zip::<f32, f32, 4>(a, b, single::min),
        0xe9 => zip::<f32, f32, 4>(a, b, single::max),
        // pmin is `b < a ? b : a`, pmax is `a < b ? b : a`.
        0xea => zip::<f32, f32, 4>(a, b, |x, y| if y < x { y } else { x }),
        0xeb => zip::<f32, f32, 4>(a, b, |x, y| if x < y { y } else { x }),
        0xf0 => zip::<f64, f64, 2>(a, b, |x, y| double::binary(x, y, |x, y| x + y)),
        0xf1 => zip::<f64, f64, 2>(a, b, |x, y| double::binary(x, y, |x, y| x - y)),
        0xf2 => zip::<f64, f64, 2>(a, b, |x, y| double::binary(x, y, |x, y| x * y)),
        0xf3 => zip::<f64, f64, 2>(a, b, |x, y| double::binary(x, y, |x, y| x / y)),
        0xf4 => zip::<f64, f64, 2>(a, b, double::min),
        0xf5 => zip::<f64, f64, 2>(a, b, double::max),
        0xf6 => zip::<f64, f64, 2>(a, b, |x, y| if y < x { y } else { x }),
        0xf7 => zip::<f64, f64, 2>(a, b, |x, y| if x < y { y } else { x }),
        // relaxed_swizzle is `pshufb`: the top bit of an index zeroes.
        0x100 => swizzle(a, b, |i| (i < 128).then_some(usize::from(i & 15))),
        // The relaxed minimum and maximum are `minps` and `maxps`.
        0x10d => zip::<f32, f32, 4>(a, b, single::lesser),
        0x10e => zip::<f32, f32, 4>(a, b, single::greater),
        0x10f => zip::<f64, f64, 2>(a, b, double::lesser),
        0x110 => zip::<f64, f64, 2>(a, b, double::greater),
        0x112 => relaxed_dot(a, b),
        _ => return None,
    })
}

pub(super) fn ternary(op: u16, a: u128, b: u128, c: u128) -> Option<u128> {
    Some(match op {
        0x52 => (a & c) | (b & !c),
        // Every relaxed lane select is `pblendvb`: by the top bit of each
        // byte of the mask, whatever the lane width.
        0x109..=0x10c => {
            let mask = map::<i8, i8, 16>(c, |x| x >> 7);
            (a & mask) | (b & !mask)
        }
        // relaxed_madd is `a * b + c` and nmadd `c - a * b`, each rounded
        // twice.
        0x105 => zip::<f32, f32, 4>(multiply_single(a, b), c, |x, y| {
            single::binary(x, y, |x, y| x + y)
        }),
        0x106 => zip::<f32, f32, 4>(c, multiply_single(a, b), |x, y| {
            single::binary(x, y, |x, y| x - y)
        }),
        0x107 => zip::<f64, f64, 2>(multiply_double(a, b), c, |x, y| {
            double::binary(x, y, |x, y| x + y)
        }),
        0x108 => zip::<f64, f64, 2>(c, multiply_double(a, b), |x, y| {
            double::binary(x, y, |x, y| x - y)
        }),
        0x113 => {
            let words = pairs::<i16, i32, 8, 4>(relaxed_dot(a, b), 0, |x, y, _, _| {
                i32::from(x) + i32::from(y)
            });
            zip::<u32, u32, 4>(words, c, u32::wrapping_add)
        }
        _ => return None,
    })
}

fn multiply_single(a: u128, b: u128) -> u128 {
    zip::<f32, f32, 4>(a, b, |x, y| single::binary(x, y, |x, y| x * y))
}

fn multiply_double(a: u128, b: u128) -> u128 {
    zip::<f64, f64, 2>(a, b, |x, y| double::binary(x, y, |x, y| x * y))
}

pub(super) fn shift(op: u16, a: u128, count: u32) -> Option<u128> {
    Some(match op {
        0x6b => map::<u8, u8, 16>(a, |x| x.wrapping_shl(count)),
        0x6c => map::<i8, i8, 16>(a, |x| x.wrapping_shr(count)),
        0x6d => map::<u8, u8, 16>(a, |x| x.wrapping_shr(count)),
        0x8b => map::<u16, u16, 8>(a, |x| x.wrapping_shl(count)),
        0x8c => map::<i16, i16, 8>(a, |x| x.wrapping_shr(count)),
        0x8d => map::<u16, u16, 8>(a, |x| x.wrapping_shr(count)),
        0xab => map::<u32, u32, 4>(a, |x| x.wrapping_shl(count)),
        0xac => map::<i32, i32, 4>(a, |x| x.wrapping_shr(count)),
        0xad => map::<u32, u32, 4>(a, |x| x.wrapping_shr(count)),
        0xcb => map::<u64, u64, 2>(a, |x| x.wrapping_shl(count)),
        0xcc => map::<i64, i64, 2>(a, |x| x.wrapping_shr(count)),
        0xcd => map::<u64, u64, 2>(a, |x| x.wrapping_shr(count)),
        _ => return None,
    })
}

pub(super) fn test(op: u16, a: u128) -> Option<u32> {
    fn mask<T: Lane + Default, const N: usize>(a: u128, set: impl Fn(T) -> bool) -> u32 {
        split::<T, N>(a)
            .into_iter()
            .enumerate()
            .fold(0, |bits, (i, lane)| bits | (u32::from(set(lane)) << i))
    }
    Some(match op {
        0x53 => u32::from(a != 0),
        0x63 => u32::from(split::<u8, 16>(a).iter().all(|&x| x != 0)),
        0x83 => u32::from(split::<u16, 8>(a).iter().all(|&x| x != 0)),
        0xa3 => u32::from(split::<u32, 4>(a).iter().all(|&x| x != 0)),
        0xc3 => u32::from(split::<u64, 2>(a).iter().all(|&x| x != 0)),
        0x64 => mask::<i8, 16>(a, |x| x < 0),
        0x84 => mask::<i16, 8>(a, |x| x < 0),
        0xa4 => mask::<i32, 4>(a, |x| x < 0),
        0xc4 => mask::<i64, 2>(a, |x| x < 0),
        _ => return None,
    })
}

/// The vector a `splat` of the scalar slot makes.
pub(super) fn splat(op: u16, value: u64) -> Option<u128> {
    Some(match op {
        0x0f => join([value as u8; 16]),
        0x10 => join([value as u16; 8]),
        0x11 | 0x13 => join([value as u32; 4]),
        0x12 | 0x14 => join([value; 2]),
        _ => return None,
    })
}

/// The scalar slot an `extract_lane` gives; the lane was validated.
pub(super) fn extract(op: u16, a: u128, lane: u8) -> Option<u64> {
    let lane = usize::from(lane);
    Some(match op {
        0x15 => u64::from(i32::from(*split::<i8, 16>(a).get(lane)?) as u32),
        0x16 => u64::from(*split::<u8, 16>(a).get(lane)?),
        0x18 => u64::from(i32::from(*split::<i16, 8>(a).get(lane)?) as u32),
        0x19 => u64::from(*split::<u16, 8>(a).get(lane)?),
        0x1b | 0x1f => u64::from(*split::<u32, 4>(a).get(lane)?),
        0x1d | 0x21 => *split::<u64, 2>(a).get(lane)?,
        _ => return None,
    })
}

/// `a` with the low bytes of `value` put in the lane of `size` bytes.
pub(super) fn replace(size: usize, a: u128, value: u64, lane: u8) -> Option<u128> {
    let mut bytes = a.to_le_bytes();
    let start = usize::from(lane).checked_mul(size)?;
    bytes
        .get_mut(start..start.checked_add(size)?)?
        .copy_from_slice(value.to_le_bytes().get(..size)?);
    Some(u128::from_le_bytes(bytes))
}

/// The vector a load other than a lane load makes of the bytes it read,
/// which arrive zero-extended.
pub(super) fn load(op: u16, raw: u128) -> Result<u128, Trap> {
    Ok(match op {
        0x00 | 0x5c | 0x5d => raw,
        0x01 => join(widen::<i8, i16, 16, 8>(raw, false, i16::from)),
        0x02 => join(widen::<u8, u16, 16, 8>(raw, false, u16::from)),
        0x03 => join(widen::<i16, i32, 8, 4>(raw, false, i32::from)),
        0x04 => join(widen::<u16, u32, 8, 4>(raw, false, u32::from)),
        0x05 => join(widen::<i32, i64, 4, 2>(raw, false, i64::from)),
        0x06 => join(widen::<u32, u64, 4, 2>(raw, false, u64::from)),
        0x07 => join([raw as u8; 16]),
        0x08 => join([raw as u16; 8]),
        0x09 => join([raw as u32; 4]),
        0x0a => join([raw as u64; 2]),
        _ => return Err(Trap::Inconsistent),
    })
}
