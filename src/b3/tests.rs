// SPDX-License-Identifier: BSD-3-Clause
// Original jsc-rs tests: BSD-3-Clause (see LICENSE).

use super::*;

/// Boundary and near-boundary operands for both widths.
const I32_EDGES: [i32; 9] = [
    i32::MIN,
    i32::MIN + 1,
    -2,
    -1,
    0,
    1,
    2,
    i32::MAX - 1,
    i32::MAX,
];
const I64_EDGES: [i64; 9] = [
    i64::MIN,
    i64::MIN + 1,
    -2,
    -1,
    0,
    1,
    2,
    i64::MAX - 1,
    i64::MAX,
];

fn c32(value: i32) -> Const32 {
    Const32::new(value)
}

fn c64(value: i64) -> Const64 {
    Const64::new(value)
}

#[test]
fn wrapping_arithmetic_matches_two_complement() {
    for &a in &I32_EDGES {
        for &b in &I32_EDGES {
            let (x, y) = (c32(a), Some(c32(b)));
            assert_eq!(x.add(y).unwrap().value(), a.wrapping_add(b));
            assert_eq!(x.sub(y).unwrap().value(), a.wrapping_sub(b));
            assert_eq!(x.mul(y).unwrap().value(), a.wrapping_mul(b));
            assert_eq!(x.neg().value(), a.wrapping_neg());
            assert_eq!(x.add_i32(b).value(), a.wrapping_add(b));
        }
    }
    for &a in &I64_EDGES {
        for &b in &I64_EDGES {
            let (x, y) = (c64(a), Some(c64(b)));
            assert_eq!(x.add(y).unwrap().value(), a.wrapping_add(b));
            assert_eq!(x.sub(y).unwrap().value(), a.wrapping_sub(b));
            assert_eq!(x.mul(y).unwrap().value(), a.wrapping_mul(b));
            assert_eq!(x.neg().value(), a.wrapping_neg());
            // The raw operand is int32_t, so it is sign-extended before the fold.
            assert_eq!(
                x.add_i32(b as i32).value(),
                a.wrapping_add(i64::from(b as i32))
            );
        }
    }
}

#[test]
fn checked_arithmetic_declines_exactly_on_overflow() {
    for &a in &I32_EDGES {
        for &b in &I32_EDGES {
            let y = Some(c32(b));
            assert_eq!(c32(a).checked_add(y).map(|c| c.value()), a.checked_add(b));
            assert_eq!(c32(a).checked_sub(y).map(|c| c.value()), a.checked_sub(b));
            assert_eq!(c32(a).checked_mul(y).map(|c| c.value()), a.checked_mul(b));
        }
        assert_eq!(
            c32(a).checked_neg().map(|c| c.value()),
            if a == i32::MIN {
                None
            } else {
                Some(a.wrapping_neg())
            }
        );
    }
    // Focused boundaries.
    assert!(c32(i32::MAX).checked_add(Some(c32(1))).is_none());
    assert_eq!(
        c32(i32::MAX).checked_add(Some(c32(0))).unwrap().value(),
        i32::MAX
    );
    assert!(c32(i32::MIN).checked_sub(Some(c32(1))).is_none());
    assert!(c32(i32::MIN).checked_mul(Some(c32(-1))).is_none());
    assert!(c32(i32::MIN).checked_neg().is_none());
    assert_eq!(c32(-5).checked_neg().unwrap().value(), 5);

    for &a in &I64_EDGES {
        for &b in &I64_EDGES {
            let y = Some(c64(b));
            assert_eq!(c64(a).checked_add(y).map(|c| c.value()), a.checked_add(b));
            assert_eq!(c64(a).checked_sub(y).map(|c| c.value()), a.checked_sub(b));
            assert_eq!(c64(a).checked_mul(y).map(|c| c.value()), a.checked_mul(b));
        }
        assert_eq!(
            c64(a).checked_neg().map(|c| c.value()),
            if a == i64::MIN {
                None
            } else {
                Some(a.wrapping_neg())
            }
        );
    }
    assert!(c64(i64::MAX).checked_add(Some(c64(1))).is_none());
    assert!(c64(i64::MIN).checked_mul(Some(c64(-1))).is_none());
    assert!(c64(i64::MIN).checked_neg().is_none());
}

#[test]
fn non_constant_operand_declines_every_binary_fold() {
    let x32 = c32(7);
    assert!(x32.add(None).is_none());
    assert!(x32.sub(None).is_none());
    assert!(x32.mul(None).is_none());
    assert!(x32.checked_add(None).is_none());
    assert!(x32.div(None).is_none());
    assert!(x32.u_div(None).is_none());
    assert!(x32.rem(None).is_none());
    assert!(x32.u_rem(None).is_none());
    assert!(x32.bit_and(None).is_none());
    assert!(x32.shl(None).is_none());
    assert!(x32.equal(None).is_none());
    let x64 = c64(7);
    assert!(x64.add(None).is_none());
    assert!(x64.div(None).is_none());
    assert!(x64.shl(None).is_none());
    assert!(x64.equal(None).is_none());
}

#[test]
fn chill_division_and_remainder_corner_cases() {
    // (numerator, denominator, chill_div, chill_mod, chill_udiv, chill_umod)
    let table32: [(i32, i32, i32, i32, i32, i32); 6] = [
        (0, 0, 0, 0, 0, 0),
        (7, 0, 0, 0, 0, 0),
        // Signed overflow chilled to (MIN, 0); unsigned 2^31 % (2^32-1) = 2^31.
        (i32::MIN, -1, i32::MIN, 0, 0, i32::MIN),
        (i32::MIN, 1, i32::MIN, 0, i32::MIN, 0), // unsigned: 0x80000000 / 1 rem 0
        (
            -7,
            2,
            -3,
            -1,
            (0xfffffff9u32 / 2) as i32,
            (0xfffffff9u32 % 2) as i32,
        ),
        (
            7,
            -2,
            -3,
            1,
            (7u32 / 0xfffffffeu32) as i32,
            7, // 7 % (2^32 - 2) = 7
        ),
    ];
    for (a, b, div, rem, udiv, urem) in table32 {
        assert_eq!(chill_div(a, b), div, "chill_div({a}, {b})");
        assert_eq!(chill_mod(a, b), rem, "chill_mod({a}, {b})");
        assert_eq!(chill_udiv(a, b), udiv, "chill_udiv({a}, {b})");
        assert_eq!(chill_umod(a, b), urem, "chill_umod({a}, {b})");
        assert_eq!(c32(a).div(Some(c32(b))).unwrap().value(), div);
        assert_eq!(c32(a).rem(Some(c32(b))).unwrap().value(), rem);
        assert_eq!(c32(a).u_div(Some(c32(b))).unwrap().value(), udiv);
        assert_eq!(c32(a).u_rem(Some(c32(b))).unwrap().value(), urem);
    }

    let table64: [(i64, i64, i64, i64, i64, i64); 6] = [
        (0, 0, 0, 0, 0, 0),
        (9, 0, 0, 0, 0, 0),
        // Unsigned 2^63 / (2^64-1) = 0, remainder = 2^63.
        (i64::MIN, -1, i64::MIN, 0, 0, i64::MIN),
        (i64::MIN, 1, i64::MIN, 0, i64::MIN, 0), // unsigned: 0x8000...0 / 1 rem 0
        (
            -7,
            2,
            -3,
            -1,
            (0xfffffffffffffff9u64 / 2) as i64,
            (0xfffffffffffffff9u64 % 2) as i64,
        ),
        (
            7,
            -2,
            -3,
            1,
            (7u64 / 0xfffffffffffffffeu64) as i64,
            7, // 7 % (2^64 - 2) = 7
        ),
    ];
    for (a, b, div, rem, udiv, urem) in table64 {
        assert_eq!(chill_div(a, b), div, "chill_div({a}, {b})");
        assert_eq!(chill_mod(a, b), rem, "chill_mod({a}, {b})");
        assert_eq!(chill_udiv(a, b), udiv, "chill_udiv({a}, {b})");
        assert_eq!(chill_umod(a, b), urem, "chill_umod({a}, {b})");
        assert_eq!(c64(a).div(Some(c64(b))).unwrap().value(), div);
        assert_eq!(c64(a).rem(Some(c64(b))).unwrap().value(), rem);
        assert_eq!(c64(a).u_div(Some(c64(b))).unwrap().value(), udiv);
        assert_eq!(c64(a).u_rem(Some(c64(b))).unwrap().value(), urem);
    }

    // Exhaustive small-range cross-check against Rust semantics with the
    // same chill rules applied directly. The a == i32::MIN case cannot occur
    // in this range, so the chilled branches are covered by the tables above.
    for a in -40..=40i32 {
        for b in -40..=40i32 {
            let expected_div = if b == 0 { 0 } else { a / b };
            let expected_mod = if b == 0 { 0 } else { a % b };
            assert_eq!(chill_div(a, b), expected_div);
            assert_eq!(chill_mod(a, b), expected_mod);
        }
    }
}

#[test]
fn shifts_mask_the_count_and_match_wrapping_semantics() {
    // 32-bit: count masked with 31.
    for &a in &I32_EDGES {
        for shift in [-33, -32, -1, 0, 1, 31, 32, 33, 63, i32::MIN] {
            let count = (shift & 31) as u32;
            let y = Some(c32(shift));
            assert_eq!(c32(a).shl(y).unwrap().value(), a.wrapping_shl(count));
            assert_eq!(c32(a).s_shr(y).unwrap().value(), a.wrapping_shr(count));
            assert_eq!(
                c32(a).z_shr(y).unwrap().value(),
                (a as u32).wrapping_shr(count) as i32
            );
        }
    }
    // 64-bit: int32 count masked with 63.
    for &a in &I64_EDGES {
        for shift in [-65, -64, -1, 0, 1, 63, 64, 65, i32::MIN] {
            let count = (shift & 63) as u32;
            let y = Some(shift);
            assert_eq!(c64(a).shl(y).unwrap().value(), a.wrapping_shl(count));
            assert_eq!(c64(a).s_shr(y).unwrap().value(), a.wrapping_shr(count));
            assert_eq!(
                c64(a).z_shr(y).unwrap().value(),
                (a as u64).wrapping_shr(count) as i64
            );
        }
    }
    // Masking means 32 and -32+64 agree on 64-bit, and 32 == 0 on 32-bit.
    assert_eq!(
        c32(1).shl(Some(c32(32))).unwrap().value(),
        c32(1).shl(Some(c32(0))).unwrap().value()
    );
    assert_eq!(
        c64(1).shl(Some(64)).unwrap().value(),
        c64(1).shl(Some(0)).unwrap().value()
    );
    assert_eq!(c64(1).shl(Some(-64)).unwrap().value(), 1);
}

#[test]
fn rotates_match_masked_rotate_semantics() {
    for &a in &I32_EDGES {
        for shift in [-33, -1, 0, 1, 15, 31, 32, 33, i32::MIN] {
            assert_eq!(rotate_left(a, shift), a.rotate_left((shift & 31) as u32));
            assert_eq!(rotate_right(a, shift), a.rotate_right((shift & 31) as u32));
            assert_eq!(
                c32(a).rot_l(Some(c32(shift))).unwrap().value(),
                a.rotate_left((shift & 31) as u32)
            );
            assert_eq!(
                c32(a).rot_r(Some(c32(shift))).unwrap().value(),
                a.rotate_right((shift & 31) as u32)
            );
        }
    }
    for &a in &I64_EDGES {
        for shift in [-65, -1, 0, 1, 31, 63, 64, 65, i32::MIN] {
            assert_eq!(rotate_left(a, shift), a.rotate_left((shift & 63) as u32));
            assert_eq!(rotate_right(a, shift), a.rotate_right((shift & 63) as u32));
        }
    }
    // Rotate by a full width is the identity.
    assert_eq!(rotate_left(0x12345678i32, 32), 0x12345678);
    // Rotating left then right by the same (masked) count cancels.
    for shift in [0i32, 1, 7, 17, 31, 32, 100, -1, -5, -33] {
        let a = -987_654_321i32;
        let b = 0x1234_5678i32;
        assert_eq!(
            rotate_right(rotate_left(a, shift), shift),
            a,
            "a={a} shift={shift}"
        );
        assert_eq!(
            rotate_right(rotate_left(b, shift), shift),
            b,
            "b={b} shift={shift}"
        );
        assert_eq!(
            rotate_left(rotate_right(a, shift), shift),
            a,
            "a={a} shift={shift}"
        );
    }
}

#[test]
fn high_word_products_use_full_width_intermediates() {
    // 32-bit signed high word.
    assert_eq!(c32(-1).mul_high(Some(c32(-1))).unwrap().value(), 0);
    let table32: [(i32, i32, i32, i32); 4] = [
        (i32::MIN, i32::MIN, 0x40000000, 0x40000000),
        (
            0x12345678,
            0x9abcdef0u32 as i32,
            ((0x12345678i64 * (0x9abcdef0u32 as i32) as i64) >> 32) as i32,
            ((0x12345678u64 * 0x9abcdef0u64) >> 32) as u32 as i32,
        ),
        (-5, 7, -1, ((0xfffffffbu64 * 7) >> 32) as i32),
        (
            i32::MAX,
            i32::MAX,
            ((i32::MAX as i64 * i32::MAX as i64) >> 32) as i32,
            ((i32::MAX as u32 as u64 * i32::MAX as u32 as u64) >> 32) as u32 as i32,
        ),
    ];
    for (a, b, high, uhigh) in table32 {
        assert_eq!(
            c32(a).mul_high(Some(c32(b))).unwrap().value(),
            high,
            "mul_high({a}, {b})"
        );
        assert_eq!(
            c32(a).u_mul_high(Some(c32(b))).unwrap().value(),
            uhigh,
            "u_mul_high({a}, {b})"
        );
    }
    assert_eq!(
        c32(i32::MIN).mul_high(Some(c32(i32::MIN))).unwrap().value(),
        0x40000000
    );
    assert_eq!(
        c32(i32::MIN)
            .u_mul_high(Some(c32(i32::MIN)))
            .unwrap()
            .value(),
        0x40000000
    );
    // MIN * -1 is the signed high-word overflow case: product 2^31, high word 0.
    assert_eq!(c32(i32::MIN).mul_high(Some(c32(-1))).unwrap().value(), 0);
    assert_eq!(
        c32(i32::MIN).u_mul_high(Some(c32(-1))).unwrap().value(),
        0x7fffffff
    );

    // 64-bit high words via 128-bit intermediates.
    let table64: [(i64, i64, i64, i64); 4] = [
        (i64::MIN, i64::MIN, 0x4000000000000000, 0x4000000000000000),
        (i64::MAX, i64::MAX, 0x3fffffffffffffff, 0x3fffffffffffffff),
        (-5, 7, -1, ((0xffff_ffff_ffff_fffbu128 * 7) >> 64) as i64),
        (
            0x123456789abcdef0,
            -0x123456789abcdef,
            ((0x123456789abcdef0i128 * -0x123456789abcdefi128) >> 64) as i64,
            ((0x123456789abcdef0u128 * 0xfedcba9876543210u128) >> 64) as u64 as i64,
        ),
    ];
    for (a, b, high, uhigh) in table64 {
        assert_eq!(
            c64(a).mul_high(Some(c64(b))).unwrap().value(),
            high,
            "mul_high({a}, {b})"
        );
        assert_eq!(
            c64(a).u_mul_high(Some(c64(b))).unwrap().value(),
            uhigh,
            "u_mul_high({a}, {b})"
        );
    }
    assert_eq!(c64(-1).mul_high(Some(c64(-1))).unwrap().value(), 0);
    // Unsigned: (2^64-1)^2 = 2^128 - 2^65 + 1, high word 2^64 - 2.
    assert_eq!(c64(-1).u_mul_high(Some(c64(-1))).unwrap().value(), -2);
}

#[test]
fn bitwise_and_conversions() {
    for &a in &I32_EDGES {
        for &b in &I32_EDGES {
            let y = Some(c32(b));
            assert_eq!(c32(a).bit_and(y).unwrap().value(), a & b);
            assert_eq!(c32(a).bit_or(y).unwrap().value(), a | b);
            assert_eq!(c32(a).bit_xor(y).unwrap().value(), a ^ b);
        }
        assert_eq!(c32(a).bitwise_cast_f32().to_bits(), a as u32);
        assert_eq!(c32(a).i_to_d(), f64::from(a));
        assert_eq!(c32(a).i_to_f(), a as f32);
    }
    for &a in &I64_EDGES {
        for &b in &I64_EDGES {
            let y = Some(c64(b));
            assert_eq!(c64(a).bit_and(y).unwrap().value(), a & b);
            assert_eq!(c64(a).bit_or(y).unwrap().value(), a | b);
            assert_eq!(c64(a).bit_xor(y).unwrap().value(), a ^ b);
        }
        assert_eq!(c64(a).bitwise_cast_f64().to_bits(), a as u64);
        assert_eq!(c64(a).i_to_d(), a as f64);
        assert_eq!(c64(a).i_to_f(), a as f32);
    }
}

#[test]
fn comparison_boundary_shortcuts_come_before_the_operand_check() {
    // Signed boundaries decide even when the other operand is not constant.
    assert_eq!(c32(i32::MAX).less_than(None), Some(false));
    assert_eq!(c32(i32::MIN).greater_than(None), Some(false));
    assert_eq!(c32(i32::MIN).less_equal(None), Some(true));
    assert_eq!(c32(i32::MAX).greater_equal(None), Some(true));
    assert_eq!(c32(5).less_than(None), None);
    // Unsigned boundaries: 0 and -1 (UINT32_MAX).
    assert_eq!(c32(0).above(None), Some(false));
    assert_eq!(c32(-1).below(None), Some(false));
    assert_eq!(c32(-1).above_equal(None), Some(true));
    assert_eq!(c32(0).below_equal(None), Some(true));

    assert_eq!(c64(i64::MAX).less_than(None), Some(false));
    assert_eq!(c64(i64::MIN).greater_than(None), Some(false));
    assert_eq!(c64(i64::MIN).less_equal(None), Some(true));
    assert_eq!(c64(i64::MAX).greater_equal(None), Some(true));
    assert_eq!(c64(0).above(None), Some(false));
    assert_eq!(c64(-1).below(None), Some(false));
    assert_eq!(c64(-1).above_equal(None), Some(true));
    assert_eq!(c64(0).below_equal(None), Some(true));

    // Ordinary comparisons on constant pairs.
    for &a in &I32_EDGES {
        for &b in &I32_EDGES {
            let x = c32(a);
            let y = Some(c32(b));
            assert_eq!(x.equal(y), Some(a == b));
            assert_eq!(x.not_equal(y), Some(a != b));
            assert_eq!(x.less_than(y), Some(a < b));
            assert_eq!(x.greater_than(y), Some(a > b));
            assert_eq!(x.less_equal(y), Some(a <= b));
            assert_eq!(x.greater_equal(y), Some(a >= b));
            let (ua, ub) = (a as u32, b as u32);
            assert_eq!(x.above(y), Some(ua > ub));
            assert_eq!(x.below(y), Some(ua < ub));
            assert_eq!(x.above_equal(y), Some(ua >= ub));
            assert_eq!(x.below_equal(y), Some(ua <= ub));
        }
    }
    for &a in &I64_EDGES {
        for &b in &I64_EDGES {
            let x = c64(a);
            let y = Some(c64(b));
            assert_eq!(x.equal(y), Some(a == b));
            assert_eq!(x.less_than(y), Some(a < b));
            let (ua, ub) = (a as u64, b as u64);
            assert_eq!(x.above(y), Some(ua > ub));
            assert_eq!(x.below(y), Some(ua < ub));
            assert_eq!(x.above_equal(y), Some(ua >= ub));
            assert_eq!(x.below_equal(y), Some(ua <= ub));
        }
    }
}

// ---- Floating-point folds (ConstDouble / ConstFloat) ----

fn d(value: f64) -> ConstDouble {
    ConstDouble::new(value)
}

/// Normalize a double for comparison: NaN payloads are not semantically
/// meaningful (the hardware propagates either quieted operand), so any NaN
/// compares equal to the canonical quiet NaN.
fn norm64(value: f64) -> u64 {
    if value.is_nan() {
        P_NAN_BITS
    } else {
        value.to_bits()
    }
}

/// Float counterpart of [`norm64`].
fn norm32(value: f32) -> u32 {
    if value.is_nan() {
        0x7fc0_0000
    } else {
        value.to_bits()
    }
}

fn f(value: f32) -> ConstFloat {
    ConstFloat::new(value)
}

/// Edge doubles: NaNs (pure and signaling-payload), signed zeros, infinities
/// and ordinary values.
const F64_EDGES: [f64; 12] = [
    f64::NAN,
    f64::from_bits(0x7ff8_0000_0000_0000), // PNaN
    f64::from_bits(0x7ff0_0000_0000_0001), // signaling NaN payload
    -f64::NAN,
    0.0,
    -0.0,
    f64::INFINITY,
    f64::NEG_INFINITY,
    1.5,
    -2.5,
    f64::MIN_POSITIVE,
    f64::MAX,
];

#[test]
fn double_arithmetic_follows_ieee() {
    for &a in &F64_EDGES {
        for &b in &F64_EDGES {
            let (x, y) = (d(a), Some(d(b)));
            let r = norm64;
            assert_eq!(r(x.add(y).unwrap().value()), r(a + b), "add({a}, {b})");
            assert_eq!(r(x.sub(y).unwrap().value()), r(a - b), "sub({a}, {b})");
            assert_eq!(r(x.mul(y).unwrap().value()), r(a * b), "mul({a}, {b})");
            assert_eq!(r(x.div(y).unwrap().value()), r(a / b), "div({a}, {b})");
            assert_eq!(r(x.rem(y).unwrap().value()), r(a % b), "fmod({a}, {b})");
        }
        assert_eq!(norm64(d(a).neg().value()), norm64(-a));
        assert_eq!(norm64(d(a).add_i32(3).value()), norm64(a + 3.0f64));
    }
    // Division by zero is NOT chilled for doubles.
    assert_eq!(d(1.0).div(Some(d(0.0))).unwrap().value(), f64::INFINITY);
    assert_eq!(
        d(-1.0).div(Some(d(0.0))).unwrap().value(),
        f64::NEG_INFINITY
    );
    assert!(d(0.0).div(Some(d(0.0))).unwrap().value().is_nan());
    assert!(d(5.0).rem(Some(d(0.0))).unwrap().value().is_nan());
}

#[test]
fn double_unary_folds_and_conversions() {
    for &a in &F64_EDGES {
        let x = d(a);
        assert_eq!(x.abs().value().to_bits(), a.abs().to_bits());
        assert_eq!(x.ceil().value().to_bits(), a.ceil().to_bits());
        assert_eq!(x.floor().value().to_bits(), a.floor().to_bits());
        assert_eq!(x.trunc().value().to_bits(), a.trunc().to_bits());
        assert_eq!(x.sqrt().value().to_bits(), a.sqrt().to_bits());
        // bitwise cast round-trips the payload.
        assert_eq!(
            d(f64::from_bits(x.bitwise_cast_i64() as u64))
                .value()
                .to_bits(),
            a.to_bits()
        );
    }
    // sqrt of a negative is NaN, IEEE.
    assert!(d(-1.0).sqrt().value().is_nan());
    // double_to_float narrows like the hardware conversion: finite overflow of
    // f64::MAX narrows to +Inf (pinned doubleToFloatConstant does not refuse).
    assert_eq!(d(f64::MAX).double_to_float().value(), f32::INFINITY);
    assert_eq!(d(1.5).double_to_float().value(), 1.5f32);
    assert_eq!(d(f64::INFINITY).double_to_float().value(), f32::INFINITY);
}

#[test]
fn purify_nan_maps_every_nan_to_the_pure_nan() {
    assert_eq!(purify_nan(f64::NAN).to_bits(), 0x7ff8_0000_0000_0000);
    assert_eq!(
        purify_nan(f64::from_bits(0x7ff0_0000_0000_0001)).to_bits(),
        0x7ff8_0000_0000_0000
    );
    assert_eq!(purify_nan(-f64::NAN).to_bits(), 0x7ff8_0000_0000_0000);
    assert_eq!(purify_nan(1.5), 1.5);
    assert_eq!(purify_nan(-0.0).to_bits(), (-0.0f64).to_bits());
    assert_eq!(purify_nan(f64::NEG_INFINITY), f64::NEG_INFINITY);
    // Through the folds.
    assert_eq!(
        d(f64::from_bits(0x7ff0_0000_0000_0001))
            .purify_nan()
            .value()
            .to_bits(),
        P_NAN_BITS
    );
    assert_eq!(d(f64::NAN).purify_nan().value().to_bits(), P_NAN_BITS);
    assert_eq!(
        f(f32::from_bits(0x7f80_0001))
            .purify_nan()
            .value()
            .to_bits(),
        0x7fc0_0000
    );
    assert_eq!(purify_nan_f32(f32::NAN).to_bits(), 0x7fc0_0000);
    assert_eq!(purify_nan_f32(2.5), 2.5);
}

#[test]
fn f_min_f_max_handle_nan_and_signed_zero() {
    // NaN in either operand yields a + b (a NaN).
    assert!(f_min(1.0f64, f64::NAN).is_nan());
    assert!(f_max(f64::NAN, 1.0).is_nan());
    // Opposite-signed zeros: fMin gives -0, fMax gives +0.
    assert_eq!(f_min(0.0f64, -0.0).to_bits(), (-0.0f64).to_bits());
    assert_eq!(f_max(0.0f64, -0.0).to_bits(), 0.0f64.to_bits());
    assert_eq!(f_min(-0.0f64, 0.0).to_bits(), (-0.0f64).to_bits());
    assert_eq!(f_max(-0.0f64, 0.0).to_bits(), 0.0f64.to_bits());
    // Same-signed zeros keep that sign.
    assert_eq!(f_min(-0.0f64, -0.0).to_bits(), (-0.0f64).to_bits());
    assert_eq!(f_max(0.0f64, 0.0).to_bits(), 0.0f64.to_bits());
    // Ordinary ordering.
    assert_eq!(f_min(3.0f64, 7.0), 3.0);
    assert_eq!(f_max(3.0f64, 7.0), 7.0);
    assert_eq!(f_min(f64::NEG_INFINITY, 0.0), f64::NEG_INFINITY);
    assert_eq!(f_max(f64::INFINITY, 0.0), f64::INFINITY);
    // Through the ConstDouble folds.
    assert_eq!(
        d(0.0).f_min(Some(d(-0.0))).unwrap().value().to_bits(),
        (-0.0f64).to_bits()
    );
    assert_eq!(
        d(-0.0).f_max(Some(d(0.0))).unwrap().value().to_bits(),
        0.0f64.to_bits()
    );
    assert!(d(1.0).f_min(Some(d(f64::NAN))).unwrap().value().is_nan());
    // Float variants.
    assert_eq!(f_min(0.0f32, -0.0).to_bits(), (-0.0f32).to_bits());
    assert_eq!(f_max(-0.0f32, 0.0).to_bits(), 0.0f32.to_bits());
    assert_eq!(
        d(0.0).f_min(Some(d(0.0))).unwrap().value().to_bits(),
        0.0f64.to_bits()
    );
}

#[test]
fn double_comparison_folds_with_nan_and_signed_zero() {
    for &a in &F64_EDGES {
        for &b in &F64_EDGES {
            let x = d(a);
            let y = Some(d(b));
            assert_eq!(x.equal(y), Some(a == b), "eq({a}, {b})");
            assert_eq!(x.not_equal(y), Some(a != b), "ne({a}, {b})");
            assert_eq!(x.less_than(y), Some(a < b), "lt({a}, {b})");
            assert_eq!(x.greater_than(y), Some(a > b), "gt({a}, {b})");
            assert_eq!(x.less_equal(y), Some(a <= b), "le({a}, {b})");
            assert_eq!(x.greater_equal(y), Some(a >= b), "ge({a}, {b})");
            // equalOrUnordered: NaN receiver is always true even without an
            // operand.
            let expected_eou = if a.is_nan() {
                true
            } else {
                a.is_nan() || b.is_nan() || a == b
            };
            assert_eq!(x.equal_or_unordered(y), Some(expected_eou), "eou({a}, {b})");
        }
        // NaN receiver decides equalOrUnordered even for a non-constant other.
        assert_eq!(d(f64::NAN).equal_or_unordered(None), Some(true));
        assert_eq!(d(1.0).equal_or_unordered(None), None);
    }
    // Signed zero compares equal, and ordered comparisons see it as zero.
    assert_eq!(d(0.0).equal(Some(d(-0.0))), Some(true));
    assert_eq!(d(0.0).less_than(Some(d(-0.0))), Some(false));
    assert_eq!(d(-0.0).greater_equal(Some(d(0.0))), Some(true));
    // NaN makes every ordered comparison false, not_equal true.
    assert_eq!(d(f64::NAN).less_than(Some(d(1.0))), Some(false));
    assert_eq!(d(1.0).less_than(Some(d(f64::NAN))), Some(false));
    assert_eq!(d(f64::NAN).not_equal(Some(d(f64::NAN))), Some(true));
    assert_eq!(d(f64::NAN).equal_or_unordered(Some(d(1.0))), Some(true));
    assert_eq!(d(1.0).equal_or_unordered(Some(d(f64::NAN))), Some(true));
    assert_eq!(d(1.0).equal_or_unordered(Some(d(2.0))), Some(false));
}

#[test]
fn float_folds_mirror_double_semantics() {
    const F32_EDGES: [f32; 10] = [
        f32::NAN,
        f32::from_bits(0x7f80_0001),
        0.0,
        -0.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        1.5,
        -2.5,
        f32::MIN_POSITIVE,
        f32::MAX,
    ];
    for &a in &F32_EDGES {
        for &b in &F32_EDGES {
            let (x, y) = (f(a), Some(f(b)));
            let r = norm32;
            assert_eq!(r(x.add(y).unwrap().value()), r(a + b));
            assert_eq!(r(x.sub(y).unwrap().value()), r(a - b));
            assert_eq!(r(x.mul(y).unwrap().value()), r(a * b));
            assert_eq!(r(x.div(y).unwrap().value()), r(a / b));
            assert_eq!(x.equal(y), Some(a == b));
            assert_eq!(x.less_than(y), Some(a < b));
            let expected_eou = if a.is_nan() {
                true
            } else {
                b.is_nan() || a == b
            };
            assert_eq!(x.equal_or_unordered(y), Some(expected_eou));
        }
        assert_eq!(norm32(f(a).neg().value()), norm32(-a));
        assert_eq!(norm32(f(a).abs().value()), norm32(a.abs()));
        assert_eq!(norm32(f(a).ceil().value()), norm32(a.ceil()));
        assert_eq!(norm32(f(a).floor().value()), norm32(a.floor()));
        assert_eq!(norm32(f(a).trunc().value()), norm32(a.trunc()));
        assert_eq!(
            norm32(f(a).sqrt().value()),
            norm32((a as f64).sqrt() as f32)
        );
        assert_eq!(
            norm32(f(f32::from_bits(f(a).bitwise_cast_i32() as u32)).value()),
            norm32(a)
        );
        // float_to_double is exact (NaN payloads may quiet, so compare bitwise
        // only for non-NaN, else via equality of NaN-ness).
        let widened = f(a).float_to_double().value();
        assert_eq!(widened.is_nan(), a.is_nan());
        if !a.is_nan() {
            assert_eq!(widened, f64::from(a));
        }
    }
    // The pinned ConstFloatValue has no modConstant: refused by design.
    // (No `rem` method exists on ConstFloat; compile-time absence is the
    // refusal.)
    assert_eq!(f(1.0).add_i32(3).value(), 4.0f32);
    assert!(
        f(f64::MAX as f32)
            .div(Some(f(0.0)))
            .unwrap()
            .value()
            .is_infinite()
    );
}

#[test]
fn bitwise_folds_on_float_bit_patterns() {
    let a = f64::from_bits(0x7ff8_0000_0000_0000);
    let b = f64::from_bits(0x0000_0000_0000_0001);
    assert_eq!(d(a).bit_and(Some(d(b))).unwrap().value().to_bits(), 0);
    assert_eq!(
        d(a).bit_or(Some(d(b))).unwrap().value().to_bits(),
        0x7ff8_0000_0000_0001
    );
    assert_eq!(
        d(a).bit_xor(Some(d(b))).unwrap().value().to_bits(),
        0x7ff8_0000_0000_0001
    );
    let fa = f32::from_bits(0x7fc0_0000);
    let fb = f32::from_bits(0x0000_0001);
    assert_eq!(f(fa).bit_and(Some(f(fb))).unwrap().value().to_bits(), 0);
    assert_eq!(
        f(fa).bit_or(Some(f(fb))).unwrap().value().to_bits(),
        0x7fc0_0001
    );
}

#[test]
fn non_double_operand_declines_float_folds() {
    let x = d(1.0);
    assert!(x.add(None).is_none());
    assert!(x.sub(None).is_none());
    assert!(x.mul(None).is_none());
    assert!(x.div(None).is_none());
    assert!(x.rem(None).is_none());
    assert!(x.f_min(None).is_none());
    assert!(x.f_max(None).is_none());
    assert!(x.bit_and(None).is_none());
    assert!(x.equal(None).is_none());
    let y = f(1.0);
    assert!(y.add(None).is_none());
    assert!(y.div(None).is_none());
    assert!(y.equal(None).is_none());
}

// ---- SSA value representation (value.rs / procedure.rs) ----

use super::procedure::{Folded, Procedure};
use super::value::{Opcode, Origin, Reg, Type, ValueError};

#[test]
fn constants_get_stable_ids_types_and_origins() {
    let mut proc = Procedure::new();
    let c0 = proc.add_const32(Origin::NONE, -7);
    let c1 = proc.add_const64(Origin::bytecode(42), 1 << 40);
    let c2 = proc.add_const_double(Origin::bytecode(43), 2.5);
    let c3 = proc.add_const_float(Origin::NONE, -1.5);
    // Ids are assigned in insertion order and stay stable.
    assert_eq!(
        (c0.index(), c1.index(), c2.index(), c3.index()),
        (0, 1, 2, 3)
    );
    assert_eq!(proc.len(), 4);
    // Types come from the opcode, like Value::typeFor.
    assert_eq!(proc.value(c0).ty(), Type::Int32);
    assert_eq!(proc.value(c1).ty(), Type::Int64);
    assert_eq!(proc.value(c2).ty(), Type::Double);
    assert_eq!(proc.value(c3).ty(), Type::Float);
    // Origins round-trip.
    assert_eq!(proc.value(c0).origin().bytecode_index(), None);
    assert_eq!(proc.value(c1).origin().bytecode_index(), Some(42));
    // Payloads.
    assert_eq!(proc.value(c0).as_const32(), Some(-7));
    assert_eq!(proc.value(c1).as_const64(), Some(1 << 40));
    assert_eq!(proc.value(c2).as_const_double(), Some(2.5));
    assert_eq!(proc.value(c3).as_const_float(), Some(-1.5));
    // Zero children for constants.
    assert_eq!(proc.value(c0).num_children(), 0);
    assert!(proc.value(c0).kind().opcode().is_constant());
}

#[test]
fn argument_reg_is_int64_gpr() {
    let mut proc = Procedure::new();
    let arg = proc.add_argument_reg(Origin::bytecode(7), Reg::gpr(3).unwrap());
    let v = proc.value(arg);
    assert_eq!(v.opcode(), Opcode::ArgumentReg);
    // ArgumentRegValue types a GPR as pointerType() == Int64.
    assert_eq!(v.ty(), Type::Int64);
    assert_eq!(v.as_argument_reg().unwrap().index(), 3);
    assert!(Reg::gpr(3).unwrap().is_gpr());
    assert!(Reg::gpr(super::value::GPR_COUNT).is_none());
}

#[test]
fn slot_register_past_gpr_count_is_representable_in_b3_but_rejected_by_air_select() {
    let mut proc = Procedure::new();
    let b0 = proc.append_block();
    let slot = Reg::slot(super::value::GPR_COUNT);
    assert_eq!(slot.index(), super::value::GPR_COUNT);
    let arg = proc.add_argument_reg(Origin::bytecode(1), slot);
    let ret = proc.add_return(Origin::bytecode(2), Some(arg)).unwrap();
    proc.append_to_block(b0, arg).unwrap();
    proc.append_to_block(b0, ret).unwrap();
    assert_eq!(proc.value(arg).as_argument_reg(), Some(slot));
    let plan = LoweringPlan::build(&mut proc).unwrap();
    let err = super::air_select::select_lowering_plan_to_air(&proc, &plan, WorkBudget::default())
        .unwrap_err();
    assert!(
        matches!(
            err,
            ValueError::BadPayload {
                opcode: Opcode::ArgumentReg
            }
        ),
        "expected BadPayload for slot >= GPR_COUNT, got {err:?}"
    );
}

#[test]
fn type_validation_rejects_mismatched_and_void_operands() {
    let mut proc = Procedure::new();
    let a32 = proc.add_const32(Origin::NONE, 1);
    let a64 = proc.add_const64(Origin::NONE, 2);
    // Int32 vs Int64 mismatch is rejected by the typeFor rule.
    assert!(matches!(
        proc.add_add(Origin::NONE, a32, a64),
        Err(ValueError::BadType {
            opcode: Opcode::Add,
            ..
        })
    ));
    // A Return value is Void and cannot be an arithmetic operand.
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    assert!(matches!(
        proc.add_mul(Origin::NONE, a32, ret),
        Err(ValueError::BadType {
            opcode: Opcode::Mul,
            ..
        })
    ));
    // Same-type operands are accepted and typed from the first child.
    let sum = proc.add_add(Origin::bytecode(9), a32, a32).unwrap();
    assert_eq!(proc.value(sum).ty(), Type::Int32);
    assert_eq!(proc.value(sum).num_children(), 2);
    assert_eq!(proc.value(sum).child(0), a32);
    assert_eq!(proc.value(sum).child(1), a32);
    // The arena did not grow on the rejected constructions.
    assert_eq!(proc.len(), 4);
}

#[test]
fn identity_and_return_shapes() {
    let mut proc = Procedure::new();
    let c = proc.add_const32(Origin::NONE, 5);
    let id = proc.add_identity(Origin::bytecode(1), c).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int32);
    assert_eq!(proc.value(id).num_children(), 1);
    let ret = proc.add_return(Origin::bytecode(2), Some(id)).unwrap();
    let ret_void = proc.add_return(Origin::NONE, None).unwrap();
    assert_eq!(proc.value(ret).ty(), Type::Void);
    assert_eq!(proc.value(ret).num_children(), 1);
    assert_eq!(proc.value(ret_void).num_children(), 0);
}

#[test]
fn chill_kind_only_on_div_mod() {
    assert!(super::value::Kind::chill(Opcode::Div).is_chill());
    assert!(super::value::Kind::chill(Opcode::Mod).is_chill());
    assert!(!super::value::Kind::new(Opcode::Div).is_chill());
    assert!(!super::value::Kind::new(Opcode::Add).has_is_chill());
    let result = std::panic::catch_unwind(|| super::value::Kind::chill(Opcode::Add));
    assert!(result.is_err());
}

#[test]
fn folds_through_the_representation_match_the_fold_types() {
    let mut proc = Procedure::new();
    // Int32: 40 + 2 folds to 42 through Const32::add.
    let a = proc.add_const32(Origin::NONE, 40);
    let b = proc.add_const32(Origin::NONE, 2);
    let sum = proc.add_add(Origin::bytecode(3), a, b).unwrap();
    assert_eq!(proc.fold_binary(sum), Some(Folded::I32(42)));
    assert_eq!(proc.fold_binary(sum).unwrap().ty(), Type::Int32);
    // Chilled div corner: MIN / -1 folds to MIN, x / 0 folds to 0.
    let min = proc.add_const32(Origin::NONE, i32::MIN);
    let minus_one = proc.add_const32(Origin::NONE, -1);
    let d = proc.add_chill_div(Origin::NONE, min, minus_one).unwrap();
    assert_eq!(proc.fold_binary(d), Some(Folded::I32(i32::MIN)));
    let zero = proc.add_const32(Origin::NONE, 0);
    let dz = proc.add_chill_div(Origin::NONE, min, zero).unwrap();
    assert_eq!(proc.fold_binary(dz), Some(Folded::I32(0)));
    let m = proc.add_chill_mod(Origin::NONE, min, minus_one).unwrap();
    assert_eq!(proc.fold_binary(m), Some(Folded::I32(0)));
    // Int64 wrapping mul.
    let x = proc.add_const64(Origin::NONE, i64::MAX);
    let y = proc.add_const64(Origin::NONE, 2);
    let prod = proc.add_mul(Origin::NONE, x, y).unwrap();
    assert_eq!(proc.fold_binary(prod), Some(Folded::I64(-2)));
    // Non-constant child: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let mixed = proc.add_add(Origin::NONE, a, arg).unwrap_err(); // type mismatch Int32 vs Int64
    assert!(matches!(mixed, ValueError::BadType { .. }));
    let arg64 = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let x2 = proc.add_const64(Origin::NONE, 3);
    let nf = proc.add_add(Origin::NONE, x2, arg64).unwrap();
    assert_eq!(proc.fold_binary(nf), None);
    // Double: 1.5 + 2.25, and 1.0 / 0.0 is +Inf (unchilled IEEE).
    let d1 = proc.add_const_double(Origin::NONE, 1.5);
    let d2 = proc.add_const_double(Origin::NONE, 2.25);
    let dsum = proc
        .add_binary(Opcode::Add, false, Origin::NONE, d1, d2)
        .unwrap();
    assert_eq!(proc.fold_binary(dsum), Some(Folded::F64(3.75)));
    let zero_d = proc.add_const_double(Origin::NONE, 0.0);
    let dinf = proc
        .add_binary(Opcode::Div, false, Origin::NONE, d1, zero_d)
        .unwrap();
    match proc.fold_binary(dinf) {
        Some(Folded::F64(v)) => assert_eq!(v, f64::INFINITY),
        other => panic!("expected F64(+Inf), got {other:?}"),
    }
    // Float mul.
    let f1 = proc.add_const_float(Origin::NONE, 1.5f32);
    let f2 = proc.add_const_float(Origin::NONE, 4.0f32);
    let fprod = proc
        .add_binary(Opcode::Mul, false, Origin::NONE, f1, f2)
        .unwrap();
    assert_eq!(proc.fold_binary(fprod), Some(Folded::F32(6.0)));
}

#[test]
fn return_value_follows_identity_chains() {
    let mut proc = Procedure::new();
    let c = proc.add_const32(Origin::NONE, 11);
    let id = proc.add_identity(Origin::NONE, c).unwrap();
    let ret = proc.add_return(Origin::bytecode(5), Some(id)).unwrap();
    assert_eq!(proc.return_value(ret), Some(Folded::I32(11)));
    let ret_void = proc.add_return(Origin::NONE, None).unwrap();
    assert_eq!(proc.return_value(ret_void), None);
}

// ---- Checked Int32 arithmetic and overflow exits (CheckAdd/CheckSub/CheckMul) ----

use super::procedure::CheckedFold;

#[test]
fn checked_ops_have_two_children_int_type_and_exit_sideways() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(20), 10);
    let b = proc.add_const32(Origin::bytecode(21), 32);
    for (origin_index, name, id) in [
        (
            22u32,
            "CheckAdd",
            proc.add_check_add(Origin::bytecode(22), a, b).unwrap(),
        ),
        (
            23,
            "CheckSub",
            proc.add_check_sub(Origin::bytecode(23), a, b).unwrap(),
        ),
        (
            24,
            "CheckMul",
            proc.add_check_mul(Origin::bytecode(24), a, b).unwrap(),
        ),
    ] {
        let v = proc.value(id);
        assert_eq!(v.num_children(), 2, "{name} has two children");
        assert_eq!(v.ty(), Type::Int32, "{name} keeps the operand type");
        assert!(v.exits_sideways(), "{name} is an overflow exit");
        assert_eq!(
            v.origin().bytecode_index(),
            Some(origin_index),
            "{name} keeps its origin"
        );
        assert_eq!(v.child(0), a);
        assert_eq!(v.child(1), b);
        // Checked ops are not plain-payload values and do not fold via
        // fold_binary; they go through fold_checked.
        assert_eq!(proc.fold_binary(id), None);
    }
}

#[test]
fn checked_type_validation_rejects_non_int_and_mismatched_operands() {
    let mut proc = Procedure::new();
    let a32 = proc.add_const32(Origin::NONE, 1);
    let a64 = proc.add_const64(Origin::NONE, 2);
    let ad = proc.add_const_double(Origin::NONE, 3.0);
    // Int64 operands are accepted (type is Int64) ...
    assert!(proc.add_check_add(Origin::NONE, a64, a64).is_ok());
    // ... but Int32 vs Int64 is a type error (CheckValue asserts
    // left->type() == right->type()).
    assert!(matches!(
        proc.add_check_sub(Origin::NONE, a32, a64),
        Err(ValueError::BadType {
            opcode: Opcode::CheckSub,
            ..
        })
    ));
    // Floats are rejected (CheckValue asserts type().isInt()).
    assert!(matches!(
        proc.add_check_mul(Origin::NONE, ad, ad),
        Err(ValueError::BadType {
            opcode: Opcode::CheckMul,
            ..
        })
    ));
}

#[test]
fn checked_folds_match_checked_int_semantics_at_extrema() {
    let mut proc = Procedure::new();
    // (a, b, op) -> expected CheckedFold for Int32.
    let table: [((i32, i32), &str, CheckedFold); 12] = [
        ((i32::MAX, 1), "add", CheckedFold::Overflow),
        (
            (i32::MAX, 0),
            "add",
            CheckedFold::Value(Folded::I32(i32::MAX)),
        ),
        ((i32::MIN, -1), "add", CheckedFold::Overflow),
        (
            (i32::MIN, 1),
            "add",
            CheckedFold::Value(Folded::I32(i32::MIN + 1)),
        ),
        ((i32::MIN, 1), "sub", CheckedFold::Overflow),
        (
            (i32::MIN, 0),
            "sub",
            CheckedFold::Value(Folded::I32(i32::MIN)),
        ),
        ((i32::MAX, -1), "sub", CheckedFold::Overflow),
        (
            (i32::MAX, 1),
            "sub",
            CheckedFold::Value(Folded::I32(i32::MAX - 1)),
        ),
        ((i32::MIN, -1), "mul", CheckedFold::Overflow),
        (
            (i32::MIN, 1),
            "mul",
            CheckedFold::Value(Folded::I32(i32::MIN)),
        ),
        ((i32::MAX, i32::MAX), "mul", CheckedFold::Overflow),
        (
            (i32::MAX, 1),
            "mul",
            CheckedFold::Value(Folded::I32(i32::MAX)),
        ),
    ];
    for ((a, b), op, expected) in table {
        let origin_index = match op {
            "add" => 30u32,
            "sub" => 31,
            "mul" => 32,
            _ => unreachable!(),
        };
        let ca = proc.add_const32(Origin::NONE, a);
        let cb = proc.add_const32(Origin::NONE, b);
        let id = match op {
            "add" => proc
                .add_check_add(Origin::bytecode(origin_index), ca, cb)
                .unwrap(),
            "sub" => proc
                .add_check_sub(Origin::bytecode(origin_index), ca, cb)
                .unwrap(),
            "mul" => proc
                .add_check_mul(Origin::bytecode(origin_index), ca, cb)
                .unwrap(),
            _ => unreachable!(),
        };
        assert_eq!(proc.fold_checked(id), Some(expected), "Check{op}({a}, {b})");
        // The origin of the check is preserved.
        assert_eq!(proc.value(id).origin().bytecode_index(), Some(origin_index));
    }
    // Int64 extrema.
    let c64min = proc.add_const64(Origin::NONE, i64::MIN);
    let c64m1 = proc.add_const64(Origin::NONE, -1);
    let id = proc.add_check_mul(Origin::NONE, c64min, c64m1).unwrap();
    assert_eq!(proc.fold_checked(id), Some(CheckedFold::Overflow));
    let id = proc.add_check_add(Origin::NONE, c64min, c64min).unwrap();
    assert_eq!(proc.fold_checked(id), Some(CheckedFold::Overflow));
    let c64max = proc.add_const64(Origin::NONE, i64::MAX);
    let c64one = proc.add_const64(Origin::NONE, 1);
    let id = proc.add_check_add(Origin::NONE, c64max, c64one).unwrap();
    assert_eq!(proc.fold_checked(id), Some(CheckedFold::Overflow));
    let id = proc.add_check_sub(Origin::NONE, c64min, c64one).unwrap();
    assert_eq!(proc.fold_checked(id), Some(CheckedFold::Overflow));
    // Non-constant operand: no fold at all (the check stays).
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let id = proc.add_check_add(Origin::NONE, arg, c64max).unwrap();
    assert_eq!(proc.fold_checked(id), None);
}

#[test]
fn checked_fold_preserves_overflow_for_return_chain() {
    let mut proc = Procedure::new();
    let ca = proc.add_const32(Origin::NONE, i32::MAX);
    let cb = proc.add_const32(Origin::NONE, 1);
    let chk = proc.add_check_add(Origin::bytecode(40), ca, cb).unwrap();
    // Overflow: the pinned fold declines, so the exit is preserved and no
    // value is produced by folding.
    assert_eq!(proc.fold_checked(chk), Some(CheckedFold::Overflow));
    let ret = proc.add_return(Origin::bytecode(41), Some(chk)).unwrap();
    assert_eq!(proc.return_value(ret), None);
    // The check value itself still carries its origin.
    assert_eq!(proc.value(chk).origin().bytecode_index(), Some(40));
    assert_eq!(proc.value(ret).origin().bytecode_index(), Some(41));
}

// ---- Integer shifts and rotates through the SSA representation ----

#[test]
fn shift_rotate_opcodes_validate_types_and_children() {
    let mut proc = Procedure::new();
    let v64 = proc.add_const64(Origin::NONE, 0x1234_5678_9abc_def0u64 as i64);
    let v32 = proc.add_const32(Origin::NONE, -1);
    let cnt = proc.add_const32(Origin::NONE, 5);
    for op in [
        Opcode::Shl,
        Opcode::SShr,
        Opcode::ZShr,
        Opcode::RotR,
        Opcode::RotL,
    ] {
        let id = proc.add_shift(op, Origin::bytecode(70), v64, cnt).unwrap();
        let v = proc.value(id);
        assert_eq!(v.num_children(), 2);
        assert_eq!(v.ty(), Type::Int64);
        assert_eq!(v.origin().bytecode_index(), Some(70));
        assert!(!v.exits_sideways());
        // Int32 value works too.
        let id32 = proc.add_shift(op, Origin::NONE, v32, cnt).unwrap();
        assert_eq!(proc.value(id32).ty(), Type::Int32);
    }
    // The count must be Int32: an Int64 count is a type error.
    let cnt64 = proc.add_const64(Origin::NONE, 3);
    assert!(matches!(
        proc.add_shift(Opcode::Shl, Origin::NONE, v64, cnt64),
        Err(ValueError::BadType {
            opcode: Opcode::Shl,
            ..
        })
    ));
    // A float value is rejected (shifts are Int-only in the pinned typeFor).
    let f = proc.add_const_float(Origin::NONE, 1.0);
    let cnt2 = proc.add_const32(Origin::NONE, 1);
    assert!(matches!(
        proc.add_shift(Opcode::RotL, Origin::NONE, f, cnt2),
        Err(ValueError::BadType {
            opcode: Opcode::RotL,
            ..
        })
    ));
}

#[test]
fn shift_rotate_folds_mask_the_count() {
    let mut proc = Procedure::new();
    let vraw = 0x1234_5678u32 as i32;
    let v = proc.add_const32(Origin::NONE, vraw);
    // Counts beyond 31 wrap to count & 31 (pinned maskConstantShiftAmount).
    let cases: [i32; 8] = [1, 32, 33, -1, -32, 31, -33, i32::MIN];
    for count in cases {
        let c = proc.add_const32(Origin::NONE, count);
        for op in [
            Opcode::Shl,
            Opcode::SShr,
            Opcode::ZShr,
            Opcode::RotR,
            Opcode::RotL,
        ] {
            let id = proc.add_shift(op, Origin::NONE, v, c).unwrap();
            let expected = match op {
                Opcode::Shl => (vraw as u32).wrapping_shl((count & 31) as u32) as i32,
                Opcode::SShr => vraw.wrapping_shr((count & 31) as u32),
                Opcode::ZShr => ((vraw as u32).wrapping_shr((count & 31) as u32)) as i32,
                Opcode::RotR => (vraw as u32).rotate_right((count & 31) as u32) as i32,
                Opcode::RotL => (vraw as u32).rotate_left((count & 31) as u32) as i32,
                _ => unreachable!(),
            };
            assert_eq!(
                proc.fold_binary(id),
                Some(Folded::I32(expected)),
                "{op:?}({vraw}, {count})"
            );
        }
    }
    // Int64: mask is 63.
    let v64 = proc.add_const64(Origin::NONE, -1);
    for count in [1i32, 63, 64, 65, -1, -64, i32::MIN] {
        let c = proc.add_const32(Origin::NONE, count);
        let id = proc.add_shift(Opcode::Shl, Origin::NONE, v64, c).unwrap();
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I64((-1i64).wrapping_shl((count & 63) as u32))),
            "shl64(-1, {count})"
        );
        let id = proc.add_shift(Opcode::ZShr, Origin::NONE, v64, c).unwrap();
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I64(
                ((-1i64) as u64).wrapping_shr((count & 63) as u32) as i64
            )),
            "zshr64(-1, {count})"
        );
    }
    // Non-constant count does not fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let cnt64arg = arg; // ArgumentReg is Int64, so it is not a valid count.
    assert!(
        proc.add_shift(Opcode::SShr, Origin::NONE, v64, cnt64arg)
            .is_err()
    );
    let c7 = proc.add_const32(Origin::NONE, 7);
    let cnt32arg = proc.add_identity(Origin::NONE, c7).unwrap();
    let id = proc
        .add_shift(Opcode::Shl, Origin::NONE, v, cnt32arg)
        .unwrap();
    assert_eq!(
        proc.fold_binary(id),
        None,
        "Identity(const) is not a Const payload"
    );
}

// ---- Integer equality and signed/unsigned comparisons through the SSA layer ----

use super::value::COMPARE_OPCODES;

#[test]
fn compare_opcodes_validate_and_return_bool() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(100), -1);
    let b = proc.add_const32(Origin::bytecode(101), 1);
    for op in COMPARE_OPCODES {
        if op == Opcode::EqualOrUnordered {
            // Float-only opcode: Int operands are rejected (B3Validate).
            assert!(matches!(
                proc.add_compare(op, Origin::bytecode(102), a, b),
                Err(ValueError::BadType {
                    opcode: Opcode::EqualOrUnordered,
                    ..
                })
            ));
            continue;
        }
        let id = proc.add_compare(op, Origin::bytecode(102), a, b).unwrap();
        let v = proc.value(id);
        assert_eq!(v.ty(), Type::Int32, "{op:?} result is Int32 bool");
        assert!(v.returns_bool(), "{op:?} returnsBool()");
        assert_eq!(v.num_children(), 2);
        assert!(!v.exits_sideways());
        assert_eq!(v.origin().bytecode_index(), Some(102));
    }
    // Int64 operands work and still return Int32.
    let a64 = proc.add_const64(Origin::NONE, -1);
    let b64 = proc.add_const64(Origin::NONE, 1);
    let id = proc
        .add_compare(Opcode::LessThan, Origin::NONE, a64, b64)
        .unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int32);
    // Mismatched types rejected.
    assert!(matches!(
        proc.add_compare(Opcode::Equal, Origin::NONE, a, b64),
        Err(ValueError::BadType {
            opcode: Opcode::Equal,
            ..
        })
    ));
    // Unsigned comparisons reject Float/Double operands (pinned B3Validate).
    let f = proc.add_const_float(Origin::NONE, 1.0);
    for op in [
        Opcode::Above,
        Opcode::Below,
        Opcode::AboveEqual,
        Opcode::BelowEqual,
    ] {
        assert!(matches!(
            proc.add_compare(op, Origin::NONE, f, f),
            Err(ValueError::BadType { opcode, .. }) if opcode == op
        ));
    }
    // Ordered comparisons accept same-typed Float/Double and return Int32,
    // while rejecting mixed Float/Double or Int/Double operands.
    let d = proc.add_const_double(Origin::NONE, 1.0);
    let d_nan = proc.add_const_double(Origin::NONE, f64::NAN);
    let d_neg0 = proc.add_const_double(Origin::NONE, -0.0);
    let d_pos0 = proc.add_const_double(Origin::NONE, 0.0);
    for op in [
        Opcode::Equal,
        Opcode::NotEqual,
        Opcode::LessThan,
        Opcode::GreaterThan,
        Opcode::LessEqual,
        Opcode::GreaterEqual,
    ] {
        let cmp_d = proc.add_compare(op, Origin::NONE, d, d).unwrap();
        assert_eq!(proc.value(cmp_d).ty(), Type::Int32);
        let cmp_f = proc.add_compare(op, Origin::NONE, f, f).unwrap();
        assert_eq!(proc.value(cmp_f).ty(), Type::Int32);
        assert!(matches!(
            proc.add_compare(op, Origin::NONE, f, d),
            Err(ValueError::BadType { opcode, .. }) if opcode == op
        ));
        assert!(matches!(
            proc.add_compare(op, Origin::NONE, a, d),
            Err(ValueError::BadType { opcode, .. }) if opcode == op
        ));
    }
    // IEEE-754 fold checks: NaN != NaN is true; NaN == NaN / < / <= / > / >= are false; +0.0 == -0.0 is true.
    let eq_nan = proc
        .add_compare(Opcode::Equal, Origin::NONE, d_nan, d_nan)
        .unwrap();
    assert_eq!(proc.fold_binary(eq_nan), Some(Folded::I32(0)));
    let ne_nan = proc
        .add_compare(Opcode::NotEqual, Origin::NONE, d_nan, d_nan)
        .unwrap();
    assert_eq!(proc.fold_binary(ne_nan), Some(Folded::I32(1)));
    let lt_nan = proc
        .add_compare(Opcode::LessThan, Origin::NONE, d_nan, d)
        .unwrap();
    assert_eq!(proc.fold_binary(lt_nan), Some(Folded::I32(0)));
    let eq_zero = proc
        .add_compare(Opcode::Equal, Origin::NONE, d_neg0, d_pos0)
        .unwrap();
    assert_eq!(proc.fold_binary(eq_zero), Some(Folded::I32(1)));
}

#[test]
fn compare_folds_match_signed_and_unsigned_semantics() {
    let mut proc = Procedure::new();
    // (a, b) edge pairs covering signed and unsigned corners.
    let pairs: [(i32, i32); 6] = [
        (i32::MIN, i32::MAX),
        (-1, 1),
        (0, -1),
        (i32::MAX, i32::MIN),
        (5, 5),
        (0, 0),
    ];
    for (a, b) in pairs {
        let ca = proc.add_const32(Origin::NONE, a);
        let cb = proc.add_const32(Origin::NONE, b);
        for op in COMPARE_OPCODES {
            if op == Opcode::EqualOrUnordered {
                continue; // float-only; covered by its own tests
            }
            let id = proc.add_compare(op, Origin::NONE, ca, cb).unwrap();
            let (ua, ub) = (a as u32, b as u32);
            let expected = match op {
                Opcode::Equal => a == b,
                Opcode::NotEqual => a != b,
                Opcode::LessThan => a < b,
                Opcode::GreaterThan => a > b,
                Opcode::LessEqual => a <= b,
                Opcode::GreaterEqual => a >= b,
                Opcode::Above => ua > ub,
                Opcode::Below => ua < ub,
                Opcode::AboveEqual => ua >= ub,
                Opcode::BelowEqual => ua <= ub,
                _ => unreachable!(),
            };
            assert_eq!(
                proc.fold_binary(id),
                Some(Folded::I32(expected as i32)),
                "{op:?}({a}, {b})"
            );
        }
    }
    // Int64 boundary shortcuts: MAX < x is false even for non-constant other,
    // MIN > x is false, MIN <= x and MAX >= x are true.
    let cmax = proc.add_const64(Origin::NONE, i64::MAX);
    let cmin = proc.add_const64(Origin::NONE, i64::MIN);
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(1).unwrap());
    let id = proc
        .add_compare(Opcode::LessThan, Origin::NONE, cmax, arg)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I32(0)));
    let id = proc
        .add_compare(Opcode::GreaterThan, Origin::NONE, cmin, arg)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I32(0)));
    let id = proc
        .add_compare(Opcode::LessEqual, Origin::NONE, cmin, arg)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I32(1)));
    let id = proc
        .add_compare(Opcode::GreaterEqual, Origin::NONE, cmax, arg)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I32(1)));
    // Unsigned: -1 (UINT64_MAX) is below nothing, 0 below nothing; both are
    // above-equal / below-equal everything.
    let cm1 = proc.add_const64(Origin::NONE, -1);
    let zero = proc.add_const64(Origin::NONE, 0);
    let id = proc
        .add_compare(Opcode::Below, Origin::NONE, cm1, zero)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I32(0)));
    let id = proc
        .add_compare(Opcode::AboveEqual, Origin::NONE, cm1, zero)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I32(1)));
    let id = proc
        .add_compare(Opcode::Below, Origin::NONE, zero, cm1)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I32(1)));
    let id = proc
        .add_compare(Opcode::BelowEqual, Origin::NONE, zero, zero)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I32(1)));
    // Ordinary pair with a non-constant other: no fold.
    let id = proc
        .add_compare(Opcode::Equal, Origin::NONE, cmax, arg)
        .unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- Select node through the SSA representation ----

#[test]
fn select_validates_condition_and_arm_types() {
    let mut proc = Procedure::new();
    let cond = proc.add_const32(Origin::bytecode(200), 1);
    let a32 = proc.add_const32(Origin::bytecode(201), 10);
    let b32 = proc.add_const32(Origin::bytecode(202), 20);
    let id = proc
        .add_select(Origin::bytecode(203), cond, a32, b32)
        .unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Select);
    assert_eq!(v.num_children(), 3);
    assert_eq!(v.ty(), Type::Int32, "Select result type is the arm type");
    assert!(!v.returns_bool());
    assert_eq!(v.origin().bytecode_index(), Some(203));
    // Int64 arms work too.
    let a64 = proc.add_const64(Origin::NONE, 5);
    let b64 = proc.add_const64(Origin::NONE, 6);
    let id = proc.add_select(Origin::NONE, cond, a64, b64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    // Condition must be Int32: an Int64 condition is rejected.
    assert!(matches!(
        proc.add_select(Origin::NONE, a64, a32, b32),
        Err(ValueError::BadType {
            opcode: Opcode::Select,
            ..
        })
    ));
    // Arms must share a type and be non-Void.
    assert!(matches!(
        proc.add_select(Origin::NONE, cond, a32, b64),
        Err(ValueError::BadType {
            opcode: Opcode::Select,
            ..
        })
    ));
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    assert!(matches!(
        proc.add_select(Origin::NONE, cond, a32, ret),
        Err(ValueError::BadType {
            opcode: Opcode::Select,
            ..
        })
    ));
    // Wrong child count rejected (add_select with a 2-child shape is not
    // expressible, so exercise the arity rule through a compare shape):
    // Select itself always takes 3; verify via a Double arm mismatch is
    // already covered above. Here: Float arms are rejected (non-Int but the
    // rule is same-type non-Void; Float arms match each other).
    let fa = proc.add_const_float(Origin::NONE, 1.5);
    let fb = proc.add_const_float(Origin::NONE, 2.5);
    let fid = proc.add_select(Origin::NONE, cond, fa, fb).unwrap();
    assert_eq!(
        proc.value(fid).ty(),
        Type::Float,
        "Float arms keep Float type"
    );
}

#[test]
fn select_folds_known_condition_bit_exactly() {
    let mut proc = Procedure::new();
    // cond=1 picks the true arm; cond=0 the false arm; both arms constants.
    for (c, expect_true) in [(1i32, true), (0, false), (-5, true), (i32::MIN, true)] {
        let cond = proc.add_const32(Origin::NONE, c);
        let t = proc.add_const32(Origin::NONE, 0x1234_5678u32 as i32);
        let f = proc.add_const32(Origin::NONE, i32::MIN);
        let id = proc.add_select(Origin::NONE, cond, t, f).unwrap();
        let expected = if expect_true {
            0x1234_5678u32 as i32
        } else {
            i32::MIN
        };
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I32(expected)),
            "Select({c}, ...)"
        );
    }
    // Both arms the same value: folds regardless of the condition (even a
    // non-constant one), bit-exact.
    let cond_arg = proc.add_const32(Origin::NONE, 7); // constant here, but identity-wrapped below
    let idc = proc.add_identity(Origin::NONE, cond_arg).unwrap();
    let x = proc.add_const64(Origin::NONE, -99);
    let id = proc.add_select(Origin::NONE, idc, x, x).unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I64(-99)));
    // Unknown (non-constant) condition: no fold, but arms may still fold
    // individually through their own nodes.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    // ArgumentReg is Int64; build an Int32 condition via Identity over a const
    // is constant... use a comparison node as a genuinely unknown Int32 condition.
    let c1 = proc.add_const32(Origin::NONE, 1);
    let c2 = proc.add_const32(Origin::NONE, 2);
    let unknown = proc
        .add_compare(Opcode::LessThan, Origin::NONE, c1, c2)
        .unwrap();
    let t = proc.add_const32(Origin::NONE, 11);
    let f = proc.add_const32(Origin::NONE, 22);
    let id = proc.add_select(Origin::NONE, unknown, t, f).unwrap();
    assert_eq!(
        proc.fold_binary(id),
        None,
        "unknown condition does not fold"
    );
    assert_eq!(proc.fold_binary(t), Some(Folded::I32(11)));
    assert_eq!(proc.fold_binary(f), Some(Folded::I32(22)));
    let _ = arg;
}

// ---- Int32<->Int64 conversions: Trunc, ZExt32, SExt32 ----

#[test]
fn conversion_opcodes_validate_arity_and_types() {
    let mut proc = Procedure::new();
    let a64 = proc.add_const64(Origin::bytecode(400), -1);
    let a32 = proc.add_const32(Origin::bytecode(401), -1);
    // Trunc: Int64 -> Int32.
    let t = proc.add_trunc(Origin::bytecode(402), a64).unwrap();
    let tv = proc.value(t);
    assert_eq!(tv.opcode(), Opcode::Trunc);
    assert_eq!(tv.ty(), Type::Int32);
    assert_eq!(tv.num_children(), 1);
    assert_eq!(tv.origin().bytecode_index(), Some(402));
    // ZExt32/SExt32: Int32 -> Int64.
    for op in [Opcode::ZExt32, Opcode::SExt32] {
        let id = proc.add_conversion(op, Origin::bytecode(403), a32).unwrap();
        let v = proc.value(id);
        assert_eq!(v.ty(), Type::Int64);
        assert_eq!(v.num_children(), 1);
        assert_eq!(v.origin().bytecode_index(), Some(403));
    }
    // Wrong source types rejected.
    assert!(matches!(
        proc.add_trunc(Origin::NONE, a32),
        Err(ValueError::BadType {
            opcode: Opcode::Trunc,
            ..
        })
    ));
    assert!(matches!(
        proc.add_zext32(Origin::NONE, a64),
        Err(ValueError::BadType {
            opcode: Opcode::ZExt32,
            ..
        })
    ));
    assert!(matches!(
        proc.add_sext32(Origin::NONE, a64),
        Err(ValueError::BadType {
            opcode: Opcode::SExt32,
            ..
        })
    ));
    // Non-integer child rejected.
    let d = proc.add_const_double(Origin::NONE, 1.0);
    assert!(matches!(
        proc.add_trunc(Origin::NONE, d),
        Err(ValueError::BadType {
            opcode: Opcode::Trunc,
            ..
        })
    ));
}

#[test]
fn conversion_folds_match_pinned_cast_semantics_at_edges() {
    let mut proc = Procedure::new();
    // Trunc(int64) = low 32 bits as signed.
    let edges64: [i64; 6] = [i64::MIN, i64::MIN + 1, -1, 0, i64::MAX - 1, i64::MAX];
    for v in edges64 {
        let c = proc.add_const64(Origin::NONE, v);
        let id = proc.add_trunc(Origin::NONE, c).unwrap();
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I32(v as i32)),
            "Trunc({v})"
        );
    }
    // ZExt32(int32) = zero-extend the 32-bit pattern to 64.
    let edges32: [i32; 6] = [i32::MIN, i32::MIN + 1, -1, 0, i32::MAX - 1, i32::MAX];
    for v in edges32 {
        let c = proc.add_const32(Origin::NONE, v);
        let z = proc.add_zext32(Origin::NONE, c).unwrap();
        assert_eq!(
            proc.fold_binary(z),
            Some(Folded::I64((v as u32) as i64)),
            "ZExt32({v})"
        );
        let s = proc.add_sext32(Origin::NONE, c).unwrap();
        assert_eq!(
            proc.fold_binary(s),
            Some(Folded::I64(v as i64)),
            "SExt32({v})"
        );
    }
    // Non-constant child does not fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let id = proc.add_trunc(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(id), None);
    // Round-trips: Trunc(ZExt32(c)) and Trunc(SExt32(c)) are the identity on
    // Int32 constants — the inner conversion folds, but fold_binary on the
    // Trunc node itself does not (its child is a non-constant node), matching
    // the pinned optimizer which rewrites Trunc(SExt32(x))/Trunc(ZExt32(x))
    // to x rather than folding through.
    let c = proc.add_const32(Origin::NONE, -12345);
    let z = proc.add_zext32(Origin::NONE, c).unwrap();
    let t = proc.add_trunc(Origin::NONE, z).unwrap();
    assert_eq!(proc.fold_binary(z), Some(Folded::I64(0xFFFF_CFC7)));
    assert_eq!(proc.fold_binary(t), None);
    let s = proc.add_sext32(Origin::NONE, c).unwrap();
    assert_eq!(proc.fold_binary(s), Some(Folded::I64(-12345)));
    let t2 = proc.add_trunc(Origin::NONE, s).unwrap();
    assert_eq!(proc.fold_binary(t2), None);
}

// ---- BitAnd / BitOr / BitXor through the SSA representation ----

use super::value::ValueId;

#[test]
fn bitwise_opcodes_validate_types_and_keep_origin() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(600), -1);
    let b = proc.add_const32(Origin::bytecode(601), 0x0f0f);
    for op in [Opcode::BitAnd, Opcode::BitOr, Opcode::BitXor] {
        let id = proc.add_bitwise(op, Origin::bytecode(602), a, b).unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), op);
        assert_eq!(v.ty(), Type::Int32);
        assert_eq!(v.num_children(), 2);
        assert_eq!(v.origin().bytecode_index(), Some(602));
        assert!(!v.exits_sideways());
    }
    // Int64 works too.
    let a64 = proc.add_const64(Origin::NONE, -1);
    let b64 = proc.add_const64(Origin::NONE, 0xff);
    let id = proc
        .add_bitwise(Opcode::BitAnd, Origin::NONE, a64, b64)
        .unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    // Mismatched Int32/Int64 rejected; floats rejected (integer-only port).
    assert!(matches!(
        proc.add_bitwise(Opcode::BitOr, Origin::NONE, a, b64),
        Err(ValueError::BadType {
            opcode: Opcode::BitOr,
            ..
        })
    ));
    let f = proc.add_const_float(Origin::NONE, 1.0);
    assert!(matches!(
        proc.add_bitwise(Opcode::BitXor, Origin::NONE, f, f),
        Err(ValueError::BadType {
            opcode: Opcode::BitXor,
            ..
        })
    ));
}

#[test]
fn bitwise_folds_match_edge_cases() {
    let mut proc = Procedure::new();
    // (a, b) edge pairs: all-ones, zeros, sign-bit patterns, mixed.
    let pairs: [(i32, i32); 6] = [
        (-1, -1),
        (0, -1),
        (i32::MIN, i32::MAX),
        (0x5555_5555u32 as i32, 0xaaaa_aaaau32 as i32),
        (-1, 0x0f0f),
        (i32::MIN, 0),
    ];
    for (a, b) in pairs {
        let ca: ValueId = proc.add_const32(Origin::NONE, a);
        let cb = proc.add_const32(Origin::NONE, b);
        for op in [Opcode::BitAnd, Opcode::BitOr, Opcode::BitXor] {
            let id = proc.add_bitwise(op, Origin::NONE, ca, cb).unwrap();
            let expected = match op {
                Opcode::BitAnd => a & b,
                Opcode::BitOr => a | b,
                Opcode::BitXor => a ^ b,
                _ => unreachable!(),
            };
            assert_eq!(
                proc.fold_binary(id),
                Some(Folded::I32(expected)),
                "{op:?}({a}, {b})"
            );
        }
    }
    // Int64 edges.
    let a64 = proc.add_const64(Origin::NONE, -1);
    let b64 = proc.add_const64(Origin::NONE, i64::MIN);
    let id = proc
        .add_bitwise(Opcode::BitXor, Origin::NONE, a64, b64)
        .unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I64((-1i64) ^ i64::MIN)));
    // Non-constant operand: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let id = proc
        .add_bitwise(Opcode::BitAnd, Origin::NONE, arg, a64)
        .unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- Clz through the SSA representation ----

#[test]
fn clz_validates_arity_type_and_origin() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(800), 8);
    let id = proc.add_clz(Origin::bytecode(801), a).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Clz);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Int32, "Clz keeps the Int32 result type");
    assert_eq!(v.origin().bytecode_index(), Some(801));
    // Int64 input gives Int64 result.
    let a64 = proc.add_const64(Origin::NONE, 1);
    let id = proc.add_clz(Origin::NONE, a64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    // Float child rejected (B3Validate: child type must be Int).
    let f = proc.add_const_float(Origin::NONE, 1.0);
    assert!(matches!(
        proc.add_clz(Origin::NONE, f),
        Err(ValueError::BadType {
            opcode: Opcode::Clz,
            ..
        })
    ));
}

#[test]
fn clz_folds_boundary_cases() {
    let mut proc = Procedure::new();
    // (value, expected clz) for Int32: zero -> 32, all-ones -> 0, powers of two.
    let cases32: [(i32, i32); 8] = [
        (0, 32),
        (-1, 0),
        (1, 31),
        (i32::MIN, 0),
        (0x0000_ffff, 16),
        (0x00ff_ffff, 8),
        (i32::MAX, 1),
        (2, 30),
    ];
    for (v, expected) in cases32 {
        let c = proc.add_const32(Origin::NONE, v);
        let id = proc.add_clz(Origin::NONE, c).unwrap();
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I32(expected)),
            "Clz32({v})"
        );
    }
    // Int64 boundaries: zero -> 64, -1 -> 0, 1 -> 63, MIN -> 0.
    let cases64: [(i64, i64); 5] = [(0, 64), (-1, 0), (1, 63), (i64::MIN, 0), (i64::MAX, 1)];
    for (v, expected) in cases64 {
        let c = proc.add_const64(Origin::NONE, v);
        let id = proc.add_clz(Origin::NONE, c).unwrap();
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I64(expected)),
            "Clz64({v})"
        );
    }
    // Non-constant child: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let id = proc.add_clz(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- Neg through the SSA representation (Int32/Int64/Float/Double) ----

#[test]
fn neg_validates_arity_type_and_origin() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(1000), 7);
    let id = proc.add_neg(Origin::bytecode(1001), a).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Neg);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Int32, "Neg keeps the child type");
    assert_eq!(v.origin().bytecode_index(), Some(1001));
    // All four numeric types keep their type.
    let a64 = proc.add_const64(Origin::NONE, 7);
    let f = proc.add_const_float(Origin::NONE, 1.5);
    let d = proc.add_const_double(Origin::NONE, 1.5);
    for (child, ty) in [(a64, Type::Int64), (f, Type::Float), (d, Type::Double)] {
        let id = proc.add_neg(Origin::NONE, child).unwrap();
        assert_eq!(proc.value(id).ty(), ty);
    }
    // Void child rejected.
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    assert!(matches!(
        proc.add_neg(Origin::NONE, ret),
        Err(ValueError::BadType {
            opcode: Opcode::Neg,
            ..
        })
    ));
}

#[test]
fn neg_int_folds_wrap_at_minima() {
    let mut proc = Procedure::new();
    // Int32: MIN wraps to MIN (two's complement), -MIN == MIN.
    let cases32: [(i32, i32); 5] = [
        (i32::MIN, i32::MIN),
        (i32::MAX, -i32::MAX),
        (0, 0),
        (-1, 1),
        (42, -42),
    ];
    for (v, expected) in cases32 {
        let c = proc.add_const32(Origin::NONE, v);
        let id = proc.add_neg(Origin::NONE, c).unwrap();
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I32(expected)),
            "Neg32({v})"
        );
    }
    // Int64: same wrapping minimum.
    let cases64: [(i64, i64); 3] = [(i64::MIN, i64::MIN), (i64::MAX, -i64::MAX), (0, 0)];
    for (v, expected) in cases64 {
        let c = proc.add_const64(Origin::NONE, v);
        let id = proc.add_neg(Origin::NONE, c).unwrap();
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I64(expected)),
            "Neg64({v})"
        );
    }
    // Double Neg of a negative constant does not fold (checked Neg declines),
    // but plain Neg always folds; non-constant child does not.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let id = proc.add_neg(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

#[test]
fn neg_float_folds_exact_signed_zero_and_nan_payload() {
    let mut proc = Procedure::new();
    // Double: 0.0 -> -0.0 (exact sign flip), NaN payload preserved.
    let cases64f: [(f64, u64); 4] = [
        (0.0, (-0.0f64).to_bits()),
        (-0.0, 0.0f64.to_bits()),
        (f64::from_bits(0x7ff8_0000_0000_0001), 0xfff8_0000_0000_0001), // NaN payload flips sign only
        (f64::INFINITY, f64::NEG_INFINITY.to_bits()),
    ];
    for (v, expected_bits) in cases64f {
        let c = proc.add_const_double(Origin::NONE, v);
        let id = proc.add_neg(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("constant double neg folds") {
            Folded::F64(x) => assert_eq!(x.to_bits(), expected_bits, "Neg64f({v})"),
            other => panic!("expected F64, got {other:?}"),
        }
    }
    // Float: same, 32-bit.
    let c = proc.add_const_float(Origin::NONE, 0.0f32);
    let id = proc.add_neg(Origin::NONE, c).unwrap();
    match proc.fold_binary(id).unwrap() {
        Folded::F32(x) => assert_eq!(x.to_bits(), (-0.0f32).to_bits()),
        other => panic!("expected F32, got {other:?}"),
    }
    let c = proc.add_const_float(Origin::NONE, f32::from_bits(0x7fc0_0001));
    let id = proc.add_neg(Origin::NONE, c).unwrap();
    match proc.fold_binary(id).unwrap() {
        Folded::F32(x) => assert_eq!(
            x.to_bits(),
            0xffc0_0001,
            "NaN payload preserved, sign flipped"
        ),
        other => panic!("expected F32, got {other:?}"),
    }
    // Neg(Neg(x)) is the identity value x (pinned ReduceStrength rule):
    // fold through the outer Neg sees a non-constant child, so no fold at the
    // outer node, but each inner node folds individually.
    let c = proc.add_const32(Origin::NONE, -5);
    let inner = proc.add_neg(Origin::NONE, c).unwrap();
    let outer = proc.add_neg(Origin::NONE, inner).unwrap();
    assert_eq!(proc.fold_binary(inner), Some(Folded::I32(5)));
    assert_eq!(
        proc.fold_binary(outer),
        None,
        "outer Neg child is a node, not a Const payload"
    );
}

// ---- Abs for Float/Double through the SSA representation ----

#[test]
fn abs_validates_float_only_arity_type_and_origin() {
    let mut proc = Procedure::new();
    let d = proc.add_const_double(Origin::bytecode(1200), -1.5);
    let id = proc.add_abs(Origin::bytecode(1201), d).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Abs);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Double);
    assert_eq!(v.origin().bytecode_index(), Some(1201));
    let f = proc.add_const_float(Origin::NONE, -2.5);
    let id = proc.add_abs(Origin::NONE, f).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Float);
    // Integer children rejected (B3Validate: child type must be float).
    let i = proc.add_const32(Origin::NONE, -3);
    assert!(matches!(
        proc.add_abs(Origin::NONE, i),
        Err(ValueError::BadType {
            opcode: Opcode::Abs,
            ..
        })
    ));
    let i64 = proc.add_const64(Origin::NONE, -3);
    assert!(matches!(
        proc.add_abs(Origin::NONE, i64),
        Err(ValueError::BadType {
            opcode: Opcode::Abs,
            ..
        })
    ));
}

#[test]
fn abs_folds_signed_zero_infinities_and_nan_bits() {
    let mut proc = Procedure::new();
    // Double edge bit patterns and expected Abs results (fabs clears sign bit).
    let cases64: [(u64, u64); 8] = [
        (0x8000_0000_0000_0000, 0x0000_0000_0000_0000), // -0.0 -> +0.0
        (0x0000_0000_0000_0000, 0x0000_0000_0000_0000), // +0.0 -> +0.0
        (0xfff0_0000_0000_0000, 0x7ff0_0000_0000_0000), // -Inf -> +Inf
        (0x7ff0_0000_0000_0000, 0x7ff0_0000_0000_0000), // +Inf -> +Inf
        (0xfff8_0000_0000_0001, 0x7ff8_0000_0000_0001), // negative NaN payload -> positive, payload kept
        (0x7ff8_0000_0000_0001, 0x7ff8_0000_0000_0001), // NaN payload unchanged
        (0xbfe0_0000_0000_0000, 0x3fe0_0000_0000_0000), // -0.5 -> 0.5
        (0x7fef_ffff_ffff_ffff, 0x7fef_ffff_ffff_ffff), // MAX -> MAX
    ];
    for (bits, expected) in cases64 {
        let c = proc.add_const_double(Origin::NONE, f64::from_bits(bits));
        let id = proc.add_abs(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("constant abs folds") {
            Folded::F64(x) => assert_eq!(x.to_bits(), expected, "Abs64f({bits:016x})"),
            other => panic!("expected F64, got {other:?}"),
        }
    }
    // Float edges.
    let cases32: [(u32, u32); 5] = [
        (0x8000_0000, 0x0000_0000), // -0.0f -> +0.0
        (0xff80_0000, 0x7f80_0000), // -Inf -> +Inf
        (0xffc0_0001, 0x7fc0_0001), // NaN payload preserved
        (0xbf00_0000, 0x3f00_0000), // -0.5 -> 0.5
        (0x7f7f_ffff, 0x7f7f_ffff), // MAX -> MAX
    ];
    for (bits, expected) in cases32 {
        let c = proc.add_const_float(Origin::NONE, f32::from_bits(bits));
        let id = proc.add_abs(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("constant abs folds") {
            Folded::F32(x) => assert_eq!(x.to_bits(), expected, "Abs32f({bits:08x})"),
            other => panic!("expected F32, got {other:?}"),
        }
    }
    // Non-constant child: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    // ArgumentReg is Int64; build a Double via a non-constant Float chain is
    // not possible without a float-producing node, so use a compare result
    // wrapped... simplest: an Int64 arg is rejected by Abs; use Identity over
    // a const double (Identity child is not a Const payload).
    let cd = proc.add_const_double(Origin::NONE, -1.0);
    let idd = proc.add_identity(Origin::NONE, cd).unwrap();
    let id = proc.add_abs(Origin::NONE, idd).unwrap();
    assert_eq!(proc.fold_binary(id), None);
    let _ = arg;
}

// ---- Sqrt for Float/Double through the SSA representation ----

#[test]
fn sqrt_validates_float_only_arity_type_and_origin() {
    let mut proc = Procedure::new();
    let d = proc.add_const_double(Origin::bytecode(1400), 2.0);
    let id = proc.add_sqrt(Origin::bytecode(1401), d).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Sqrt);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Double);
    assert_eq!(v.origin().bytecode_index(), Some(1401));
    let f = proc.add_const_float(Origin::NONE, 9.0);
    let id = proc.add_sqrt(Origin::NONE, f).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Float);
    // Integer children rejected (B3Validate: child must be float).
    let i = proc.add_const32(Origin::NONE, 4);
    assert!(matches!(
        proc.add_sqrt(Origin::NONE, i),
        Err(ValueError::BadType {
            opcode: Opcode::Sqrt,
            ..
        })
    ));
}

#[test]
fn sqrt_folds_finite_negative_zero_infinities_and_nan() {
    let mut proc = Procedure::new();
    // Doubles: sqrt semantics per IEEE / pinned sqrtConstant.
    let cases64: [(u64, u64); 8] = [
        (0x0000_0000_0000_0000, 0x0000_0000_0000_0000), // sqrt(+0) = +0
        (0x8000_0000_0000_0000, 0x8000_0000_0000_0000), // sqrt(-0) = -0
        (0x7ff0_0000_0000_0000, 0x7ff0_0000_0000_0000), // sqrt(+Inf) = +Inf
        (0xfff0_0000_0000_0000, 0x7ff8_0000_0000_0000), // sqrt(-Inf) = NaN (canonical quiet)
        (0x8000_0000_0000_0001, 0x7ff8_0000_0000_0000), // sqrt(neg subnormal) = NaN
        (0x4000_0000_0000_0000, (2.0f64.sqrt()).to_bits()), // sqrt(2) (bit-identical to Rust f64::sqrt)
        (0x4010_0000_0000_0000, 0x4000_0000_0000_0000),     // sqrt(4) = 2
        (0x7ff8_0000_0000_0001, 0x7ff8_0000_0000_0000),     // sqrt(NaN payload) = quiet NaN here
    ];
    for (bits, expected_bits) in cases64 {
        let c = proc.add_const_double(Origin::NONE, f64::from_bits(bits));
        let id = proc.add_sqrt(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("constant sqrt folds") {
            Folded::F64(x) => {
                if expected_bits & 0x7ff0_0000_0000_0000 == 0x7ff0_0000_0000_0000
                    && expected_bits & 0x000f_ffff_ffff_ffff != 0
                {
                    assert!(x.is_nan(), "sqrt({bits:016x}) must be NaN");
                } else {
                    assert_eq!(x.to_bits(), expected_bits, "Sqrt64f({bits:016x})");
                }
            }
            other => panic!("expected F64, got {other:?}"),
        }
    }
    // Floats.
    let cases32: [(u32, u32); 5] = [
        (0x8000_0000, 0x8000_0000), // sqrt(-0) = -0
        (0x7f80_0000, 0x7f80_0000), // sqrt(+Inf) = +Inf
        (0xff80_0000, 0x7fc0_0000), // sqrt(-Inf) = NaN
        (0x4080_0000, 0x4000_0000), // sqrt(4) = 2
        (0x0000_0000, 0x0000_0000), // sqrt(+0) = +0
    ];
    for (bits, expected) in cases32 {
        let c = proc.add_const_float(Origin::NONE, f32::from_bits(bits));
        let id = proc.add_sqrt(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("constant sqrt folds") {
            Folded::F32(x) => {
                if expected & 0x7f80_0000 == 0x7f80_0000 && expected & 0x007f_ffff != 0 {
                    assert!(x.is_nan(), "sqrt({bits:08x}) must be NaN");
                } else {
                    assert_eq!(x.to_bits(), expected, "Sqrt32f({bits:08x})");
                }
            }
            other => panic!("expected F32, got {other:?}"),
        }
    }
    // Non-constant child: no fold.
    let cd = proc.add_const_double(Origin::NONE, 2.0);
    let idd = proc.add_identity(Origin::NONE, cd).unwrap();
    let id = proc.add_sqrt(Origin::NONE, idd).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- Ceil / Floor / FTrunc for Float/Double through the SSA representation ----

#[test]
fn rounding_opcodes_validate_float_only_arity_type_and_origin() {
    let mut proc = Procedure::new();
    let d = proc.add_const_double(Origin::bytecode(1600), -1.5);
    for op in [Opcode::Ceil, Opcode::Floor, Opcode::FTrunc] {
        let id = proc.add_rounding(op, Origin::bytecode(1601), d).unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), op);
        assert_eq!(v.num_children(), 1);
        assert_eq!(v.ty(), Type::Double);
        assert_eq!(v.origin().bytecode_index(), Some(1601));
    }
    let f = proc.add_const_float(Origin::NONE, 2.5);
    let id = proc.add_ceil(Origin::NONE, f).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Float);
    // Integer children rejected (float-only per B3Validate).
    let i = proc.add_const32(Origin::NONE, -3);
    assert!(matches!(
        proc.add_floor(Origin::NONE, i),
        Err(ValueError::BadType {
            opcode: Opcode::Floor,
            ..
        })
    ));
}

#[test]
fn rounding_folds_cover_negative_zero_nan_and_inexact_finite() {
    let mut proc = Procedure::new();
    // (bits, ceil, floor, trunc) as raw double bits; NaN rows marked for NaN check.
    let cases: [(u64, u64, u64, u64); 8] = [
        (
            0x8000_0000_0000_0000,
            0x8000_0000_0000_0000,
            0x8000_0000_0000_0000,
            0x8000_0000_0000_0000,
        ), // -0 -> -0 all
        (
            0x0000_0000_0000_0000,
            0x0000_0000_0000_0000,
            0x0000_0000_0000_0000,
            0x0000_0000_0000_0000,
        ), // +0 -> +0 all
        // -0.5: ceil = -0.0 (0x8000...), floor = -1.0 (0xBFF0...), trunc = -0.0 (0x8000...)
        (
            0xbfe0_0000_0000_0000,
            0x8000_0000_0000_0000,
            0xbff0_0000_0000_0000,
            0x8000_0000_0000_0000,
        ),
        (
            0x3fe0_0000_0000_0000,
            0x3ff0_0000_0000_0000,
            0x0000_0000_0000_0000,
            0x0000_0000_0000_0000,
        ), // 0.5: ceil 1, floor +0, trunc +0
        (
            0xbff0_0000_0000_0000,
            0xbff0_0000_0000_0000,
            0xbff0_0000_0000_0000,
            0xbff0_0000_0000_0000,
        ), // -1 (exact): identity
        (
            0x4000_0000_0000_0000,
            0x4000_0000_0000_0000,
            0x4000_0000_0000_0000,
            0x4000_0000_0000_0000,
        ), // 2 exact: identity
        (
            0x7ff0_0000_0000_0000,
            0x7ff0_0000_0000_0000,
            0x7ff0_0000_0000_0000,
            0x7ff0_0000_0000_0000,
        ), // +Inf
        (
            0xfff0_0000_0000_0000,
            0xfff0_0000_0000_0000,
            0xfff0_0000_0000_0000,
            0xfff0_0000_0000_0000,
        ), // -Inf
    ];
    for (bits, ceil_b, floor_b, trunc_b) in cases {
        let c = proc.add_const_double(Origin::NONE, f64::from_bits(bits));
        let idc = proc.add_ceil(Origin::NONE, c).unwrap();
        let idf = proc.add_floor(Origin::NONE, c).unwrap();
        let idt = proc.add_ftrunc(Origin::NONE, c).unwrap();
        for (id, want) in [(idc, ceil_b), (idf, floor_b), (idt, trunc_b)] {
            match proc.fold_binary(id).expect("constant rounding folds") {
                Folded::F64(x) => assert_eq!(x.to_bits(), want, "bits={bits:016x}"),
                other => panic!("expected F64, got {other:?}"),
            }
        }
    }
    // NaN input: result stays NaN (payload may be quieted; check NaN-ness + sign).
    let c = proc.add_const_double(Origin::NONE, f64::from_bits(0xfff8_0000_0000_0001));
    for id in [
        proc.add_ceil(Origin::NONE, c).unwrap(),
        proc.add_floor(Origin::NONE, c).unwrap(),
        proc.add_ftrunc(Origin::NONE, c).unwrap(),
    ] {
        match proc.fold_binary(id).expect("NaN rounding folds to NaN") {
            Folded::F64(x) => {
                assert!(x.is_nan());
                assert!(x.is_sign_negative(), "NaN sign preserved");
            }
            other => panic!("expected F64 NaN, got {other:?}"),
        }
    }
    // Float spot checks: -0.5f, 2.5f.
    let f = proc.add_const_float(Origin::NONE, -0.5f32);
    let idc = proc.add_ceil(Origin::NONE, f).unwrap();
    let idf = proc.add_floor(Origin::NONE, f).unwrap();
    let idt = proc.add_ftrunc(Origin::NONE, f).unwrap();
    assert_eq!(proc.fold_binary(idc), Some(Folded::F32(-0.0)));
    assert_eq!(proc.fold_binary(idf), Some(Folded::F32(-1.0)));
    assert_eq!(proc.fold_binary(idt), Some(Folded::F32(-0.0)));
    let f = proc.add_const_float(Origin::NONE, 2.5f32);
    let idc = proc.add_ceil(Origin::NONE, f).unwrap();
    let idf = proc.add_floor(Origin::NONE, f).unwrap();
    let idt = proc.add_ftrunc(Origin::NONE, f).unwrap();
    assert_eq!(proc.fold_binary(idc), Some(Folded::F32(3.0)));
    assert_eq!(proc.fold_binary(idf), Some(Folded::F32(2.0)));
    assert_eq!(proc.fold_binary(idt), Some(Folded::F32(2.0)));
    // Non-constant child: no fold.
    let cd = proc.add_const_double(Origin::NONE, 1.5);
    let idd = proc.add_identity(Origin::NONE, cd).unwrap();
    let id = proc.add_ceil(Origin::NONE, idd).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- FMin / FMax for Float/Double through the SSA representation ----

#[test]
fn fminmax_validate_float_only_types_and_origin() {
    let mut proc = Procedure::new();
    let a = proc.add_const_double(Origin::bytecode(1800), 1.0);
    let b = proc.add_const_double(Origin::bytecode(1801), -0.0);
    for op in [Opcode::FMin, Opcode::FMax] {
        let id = proc.add_fminmax(op, Origin::bytecode(1802), a, b).unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), op);
        assert_eq!(v.num_children(), 2);
        assert_eq!(v.ty(), Type::Double);
        assert_eq!(v.origin().bytecode_index(), Some(1802));
    }
    // Float works too.
    let f1 = proc.add_const_float(Origin::NONE, 1.0);
    let f2 = proc.add_const_float(Origin::NONE, 2.0);
    let id = proc.add_fmin(Origin::NONE, f1, f2).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Float);
    // Int operands rejected (B3Validate: type must be Float or Double).
    let i32a = proc.add_const32(Origin::NONE, 1);
    let i32b = proc.add_const32(Origin::NONE, 2);
    assert!(matches!(
        proc.add_fmax(Origin::NONE, i32a, i32b),
        Err(ValueError::BadType {
            opcode: Opcode::FMax,
            ..
        })
    ));
    // Mixed Float/Double rejected.
    assert!(matches!(
        proc.add_fmin(Origin::NONE, f1, a),
        Err(ValueError::BadType {
            opcode: Opcode::FMin,
            ..
        })
    ));
}

#[test]
fn fminmax_folds_handle_signed_zero_and_nan() {
    let mut proc = Procedure::new();
    // (a, b) double bit pairs; expected fmin/fmax bits. NaN rows checked by NaN-ness.
    let zero_p = 0x0000_0000_0000_0000u64; // +0
    let zero_n = 0x8000_0000_0000_0000u64; // -0
    let nan_p = 0x7ff8_0000_0000_0001u64; // positive NaN payload
    let nan_n = 0xfff8_0000_0000_0001u64; // negative NaN payload
    let cases: [(u64, u64, Option<u64>, Option<u64>); 6] = [
        (zero_p, zero_n, Some(zero_n), Some(zero_p)), // FMin(+0,-0) = -0; FMax = +0
        (zero_n, zero_p, Some(zero_n), Some(zero_p)),
        (nan_p, 1.0f64.to_bits(), None, None), // NaN -> NaN (a+b)
        (nan_n, 1.0f64.to_bits(), None, None),
        (
            1.0f64.to_bits(),
            2.0f64.to_bits(),
            Some(1.0f64.to_bits()),
            Some(2.0f64.to_bits()),
        ),
        (
            (-1.0f64).to_bits(),
            1.0f64.to_bits(),
            Some((-1.0f64).to_bits()),
            Some(1.0f64.to_bits()),
        ),
    ];
    for (a_bits, b_bits, min_want, max_want) in cases {
        let a = proc.add_const_double(Origin::NONE, f64::from_bits(a_bits));
        let b = proc.add_const_double(Origin::NONE, f64::from_bits(b_bits));
        let imin = proc.add_fmin(Origin::NONE, a, b).unwrap();
        let imax = proc.add_fmax(Origin::NONE, a, b).unwrap();
        for (id, want) in [(imin, min_want), (imax, max_want)] {
            match proc.fold_binary(id).expect("constant pair folds") {
                Folded::F64(x) => match want {
                    Some(w) => assert_eq!(x.to_bits(), w, "bits a={a_bits:016x} b={b_bits:016x}"),
                    None => assert!(x.is_nan(), "NaN operand must yield NaN"),
                },
                other => panic!("expected F64, got {other:?}"),
            }
        }
    }
    // Float signed-zero check.
    let fp = proc.add_const_float(Origin::NONE, 0.0f32);
    let fnz = proc.add_const_float(Origin::NONE, -0.0f32);
    let imin = proc.add_fmin(Origin::NONE, fp, fnz).unwrap();
    let imax = proc.add_fmax(Origin::NONE, fp, fnz).unwrap();
    match proc.fold_binary(imin).unwrap() {
        Folded::F32(x) => assert_eq!(x.to_bits(), (-0.0f32).to_bits()),
        other => panic!("{other:?}"),
    }
    match proc.fold_binary(imax).unwrap() {
        Folded::F32(x) => assert_eq!(x.to_bits(), 0.0f32.to_bits()),
        other => panic!("{other:?}"),
    }
    // Non-constant operand: no fold.
    let cd = proc.add_const_double(Origin::NONE, 1.0);
    let idd = proc.add_identity(Origin::NONE, cd).unwrap();
    let id = proc.add_fmin(Origin::NONE, idd, cd).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

#[test]
fn specialized_builders_reject_wrong_opcodes_before_insertion() {
    let mut p = Procedure::new();
    let origin = Origin::NONE;
    let x = p.add_const32(origin, 1);
    let y = p.add_const_double(origin, 2.0);
    let before = p.len();
    // Each input would be legal for the general builder. The specialized
    // builders must enforce the requested operation in release builds too.
    for result in [
        p.add_binary(Opcode::Add, true, origin, x, x),
        p.add_checked(Opcode::Add, origin, x, x),
        p.add_shift(Opcode::Add, origin, x, x),
        p.add_compare(Opcode::Add, origin, x, x),
        p.add_conversion(Opcode::Neg, origin, x),
        p.add_bitwise(Opcode::Add, origin, x, x),
        p.add_rounding(Opcode::Neg, origin, y),
        p.add_float_conversion(Opcode::Neg, origin, y),
        p.add_fminmax(Opcode::Add, origin, y, y),
    ] {
        assert!(
            matches!(result, Err(ValueError::BadType { .. })),
            "{result:?}"
        );
    }
    assert_eq!(p.len(), before);
}

// ---- FloatToDouble / DoubleToFloat through the SSA representation ----

#[test]
fn float_conversions_validate_exact_types_and_origin() {
    let mut proc = Procedure::new();
    let f = proc.add_const_float(Origin::bytecode(2000), 1.5);
    let id = proc.add_float_to_double(Origin::bytecode(2001), f).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::FloatToDouble);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Double, "FloatToDouble yields Double");
    assert_eq!(v.origin().bytecode_index(), Some(2001));
    let d = proc.add_const_double(Origin::NONE, 1.5);
    let id = proc.add_double_to_float(Origin::bytecode(2002), d).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::DoubleToFloat);
    assert_eq!(v.ty(), Type::Float, "DoubleToFloat yields Float");
    assert_eq!(v.origin().bytecode_index(), Some(2002));
    // Wrong source types rejected (B3Validate pins exact pairs).
    assert!(matches!(
        proc.add_float_to_double(Origin::NONE, d),
        Err(ValueError::BadType {
            opcode: Opcode::FloatToDouble,
            ..
        })
    ));
    assert!(matches!(
        proc.add_double_to_float(Origin::NONE, f),
        Err(ValueError::BadType {
            opcode: Opcode::DoubleToFloat,
            ..
        })
    ));
    let i = proc.add_const32(Origin::NONE, 1);
    assert!(matches!(
        proc.add_float_to_double(Origin::NONE, i),
        Err(ValueError::BadType {
            opcode: Opcode::FloatToDouble,
            ..
        })
    ));
}

#[test]
fn float_conversions_fold_nan_subnormals_precision_signed_zero() {
    let mut proc = Procedure::new();
    // Float -> Double is exact (every f32 is representable as f64).
    let cases_f2d: [(u32, u64); 7] = [
        (0x0000_0000, 0x0000_0000_0000_0000), // +0 -> +0
        (0x8000_0000, 0x8000_0000_0000_0000), // -0 -> -0
        (0x0000_0001, 0x36a0_0000_0000_0000), // smallest f32 subnormal -> exact f64 (2^-149)
        (0x7f7f_ffff, 0x47ef_ffff_e000_0000), // f32::MAX -> exact f64
        (0x7f80_0000, 0x7ff0_0000_0000_0000), // +Inf -> +Inf
        (0x7fc0_0001, 0x7ff8_0000_0002_0000), // NaN payload widened (quiet<<1 | payload<<1)
        (0x3f80_0000, 0x3ff0_0000_0000_0000), // 1.0 -> 1.0
    ];
    for (fb, want_db) in cases_f2d {
        let c = proc.add_const_float(Origin::NONE, f32::from_bits(fb));
        let id = proc.add_float_to_double(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("f2d folds") {
            Folded::F64(x) => {
                if fb & 0x7f80_0000 == 0x7f80_0000 && fb & 0x007f_ffff != 0 {
                    assert!(x.is_nan(), "f2d NaN stays NaN");
                } else {
                    assert_eq!(x.to_bits(), want_db, "F2D({fb:08x})");
                }
            }
            other => panic!("expected F64, got {other:?}"),
        }
    }
    // Double -> Float narrows: precision loss, overflow to Inf, subnormal
    // underflow, signed zero preserved, NaN stays NaN.
    let cases_d2f: [(u64, Option<u32>); 8] = [
        (0x0000_0000_0000_0000, Some(0x0000_0000)), // +0 -> +0
        (0x8000_0000_0000_0000, Some(0x8000_0000)), // -0 -> -0
        (0x3ff0_0000_0000_0000, Some(0x3f80_0000)), // 1.0 -> 1.0f
        (0x3ff0_0000_0000_0001, Some(0x3f80_0000)), // 1.0+half-ulp rounds down to 1.0f (even)
        (0x3ff0_0000_0000_0001 + (1u64 << 51), Some(0x3fc0_0000)), // 1.5+half-ulp-ish -> 1.5f rounds up to 0x3FC00000
        (0x41e0_0000_0000_0000, Some(0x4f00_0000)),                // 2^31 -> f32 2^31 exactly
        (0x7fef_ffff_ffff_ffff, Some(0x7f80_0000)),                // f64::MAX -> +Inf (overflow)
        (0x0000_0000_0000_0001, Some(0x0000_0000)), // smallest f64 subnormal -> +0 (underflow)
    ];
    for (db, want) in cases_d2f {
        let c = proc.add_const_double(Origin::NONE, f64::from_bits(db));
        let id = proc.add_double_to_float(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("d2f folds") {
            Folded::F32(x) => match want {
                Some(w) => assert_eq!(x.to_bits(), w, "D2F({db:016x})"),
                None => assert!(x.is_nan()),
            },
            other => panic!("expected F32, got {other:?}"),
        }
    }
    // NaN double -> NaN float.
    let c = proc.add_const_double(Origin::NONE, f64::from_bits(0xfff8_0000_0000_0001));
    let id = proc.add_double_to_float(Origin::NONE, c).unwrap();
    match proc.fold_binary(id).unwrap() {
        Folded::F32(x) => {
            assert!(x.is_nan());
            assert!(x.is_sign_negative());
        }
        other => panic!("{other:?}"),
    }
    // Non-constant child: no fold.
    let cd = proc.add_const_double(Origin::NONE, 2.5);
    let idd = proc.add_identity(Origin::NONE, cd).unwrap();
    let id = proc.add_double_to_float(Origin::NONE, idd).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- IToD / IToF (Int32/Int64 -> Double/Float) through the SSA representation ----

#[test]
fn itod_itof_validate_int_child_and_result_type() {
    let mut proc = Procedure::new();
    let i32v = proc.add_const32(Origin::bytecode(2200), -7);
    let i64v = proc.add_const64(Origin::bytecode(2201), i64::MIN);
    // IToD: Int32 and Int64 -> Double.
    for child in [i32v, i64v] {
        let id = proc.add_itod(Origin::bytecode(2202), child).unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), Opcode::IToD);
        assert_eq!(v.num_children(), 1);
        assert_eq!(v.ty(), Type::Double);
        assert_eq!(v.origin().bytecode_index(), Some(2202));
    }
    // IToF: -> Float.
    let id = proc.add_itof(Origin::bytecode(2203), i32v).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Float);
    assert_eq!(proc.value(id).origin().bytecode_index(), Some(2203));
    // Float/Double children rejected (B3Validate: child must be Int).
    let f = proc.add_const_float(Origin::NONE, 1.0);
    let d = proc.add_const_double(Origin::NONE, 1.0);
    assert!(matches!(
        proc.add_itod(Origin::NONE, f),
        Err(ValueError::BadType {
            opcode: Opcode::IToD,
            ..
        })
    ));
    assert!(matches!(
        proc.add_itof(Origin::NONE, d),
        Err(ValueError::BadType {
            opcode: Opcode::IToF,
            ..
        })
    ));
    // Wrong opcode through the specialized builder is rejected by debug_assert
    // in debug builds; here just ensure the arity rule fires for a Void child.
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    assert!(matches!(
        proc.add_itod(Origin::NONE, ret),
        Err(ValueError::BadType {
            opcode: Opcode::IToD,
            ..
        })
    ));
}

#[test]
fn itod_itof_fold_int_extrema_exactly() {
    let mut proc = Procedure::new();
    // Int32 extrema -> double/float: all Int32 values are exactly representable.
    for v in [i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX - 1, i32::MAX] {
        let c = proc.add_const32(Origin::NONE, v);
        let idd = proc.add_itod(Origin::NONE, c).unwrap();
        let idf = proc.add_itof(Origin::NONE, c).unwrap();
        match proc.fold_binary(idd).expect("itod folds") {
            Folded::F64(x) => assert_eq!(x, v as f64, "IToD({v})"),
            other => panic!("{other:?}"),
        }
        match proc.fold_binary(idf).expect("itof folds") {
            Folded::F32(x) => assert_eq!(x, v as f32, "IToF({v})"),
            other => panic!("{other:?}"),
        }
    }
    // Int64: values beyond 2^24 round to nearest even in float/double.
    for v in [
        i64::MIN,
        i64::MIN + 1,
        -1,
        0,
        1,
        i64::MAX - 1,
        i64::MAX,
        1i64 << 53,
        (1i64 << 53) + 2,
    ] {
        let c = proc.add_const64(Origin::NONE, v);
        let idd = proc.add_itod(Origin::NONE, c).unwrap();
        let idf = proc.add_itof(Origin::NONE, c).unwrap();
        match proc.fold_binary(idd).unwrap() {
            Folded::F64(x) => assert_eq!(x.to_bits(), (v as f64).to_bits(), "IToD({v})"),
            other => panic!("{other:?}"),
        }
        match proc.fold_binary(idf).unwrap() {
            Folded::F32(x) => assert_eq!(x.to_bits(), (v as f32).to_bits(), "IToF({v})"),
            other => panic!("{other:?}"),
        }
    }
    // Non-constant child: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let id = proc.add_itod(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(id), None);
    let idi = proc.add_itof(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(idi), None);
}

#[test]
fn itod_builder_rejects_wrong_opcode_in_all_builds() {
    // Specialized builder with a non-IToD/IToF opcode is rejected in every
    // build (the pinned constructor's RELEASE_ASSERT opcode check analogue).
    let mut proc = Procedure::new();
    let c = proc.add_const32(Origin::NONE, 1);
    assert!(matches!(
        proc.add_int_to_float(Opcode::Neg, Origin::NONE, c),
        Err(ValueError::BadType {
            opcode: Opcode::Neg,
            ..
        })
    ));
    assert!(matches!(
        proc.add_int_to_float(Opcode::FloatToDouble, Origin::NONE, c),
        Err(ValueError::BadType {
            opcode: Opcode::FloatToDouble,
            ..
        })
    ));
}

// ---- BitwiseCast (Int32<->Float, Int64<->Double) through the SSA representation ----

#[test]
fn bitwise_cast_validates_supported_shapes_and_origin() {
    let mut proc = Procedure::new();
    // All four supported shapes.
    let i64v = proc.add_const64(Origin::bytecode(2400), -1);
    let d = proc.add_const_double(Origin::bytecode(2401), -1.0);
    let i32v = proc.add_const32(Origin::bytecode(2402), -1);
    let f = proc.add_const_float(Origin::bytecode(2403), -1.0);
    let shapes = [
        (i64v, Type::Double),
        (d, Type::Int64),
        (i32v, Type::Float),
        (f, Type::Int32),
    ];
    for (child, want_ty) in shapes {
        let id = proc
            .add_bitwise_cast(Origin::bytecode(2404), child)
            .unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), Opcode::BitwiseCast);
        assert_eq!(v.num_children(), 1);
        assert_eq!(v.ty(), want_ty, "result type is the paired type");
        assert_ne!(
            v.ty(),
            proc.value(child).ty(),
            "type must differ (B3Validate)"
        );
        assert_eq!(v.origin().bytecode_index(), Some(2404));
    }
    // Unsupported: Void child (a Return) rejected by the public builder check.
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    assert!(matches!(
        proc.add_bitwise_cast(Origin::NONE, ret),
        Err(ValueError::BadType {
            opcode: Opcode::BitwiseCast,
            ..
        })
    ));
}

#[test]
fn bitwise_cast_folds_exact_bit_patterns() {
    let mut proc = Procedure::new();
    // Int64 -> Double: payload is the exact bits.
    // (int64 payload, the f64 whose bits equal that payload).
    let cases64: [(i64, u64); 5] = [
        (-1, 0xffff_ffff_ffff_ffff), // all-ones int -> NaN-pattern double bits
        (0, 0),                      // +0 -> +0.0 bits
        (i64::MIN, 0x8000_0000_0000_0000), // MIN int -> -0.0 bits
        (0x7ff8_0000_0000_0001u64 as i64, 0x7ff8_0000_0000_0001), // NaN payload int -> same bits
        (0x3ff0_0000_0000_0000u64 as i64, 0x3ff0_0000_0000_0000), // 1.0 bits both ways
    ];
    for (i, d_bits) in cases64 {
        let c = proc.add_const64(Origin::NONE, i);
        let id = proc.add_bitwise_cast(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("cast folds") {
            Folded::F64(x) => assert_eq!(x.to_bits(), d_bits, "I64->F64({i})"),
            other => panic!("{other:?}"),
        }
    }
    // Double -> Int64: exact reverse.
    for (i, d_bits) in cases64 {
        let c = proc.add_const_double(Origin::NONE, f64::from_bits(d_bits));
        let id = proc.add_bitwise_cast(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("cast folds") {
            Folded::I64(x) => assert_eq!(x, i, "F64->I64({d_bits:016x})"),
            other => panic!("{other:?}"),
        }
    }
    // Int32 -> Float and Float -> Int32.
    // (int32 payload, the f32 whose bits equal that payload).
    let cases32: [(i32, u32); 4] = [
        (-1, 0xffff_ffff),                    // all-ones int -> NaN-pattern f32 bits
        (0, 0),                               // +0 -> +0.0f bits
        (0x7fc0_0001u32 as i32, 0x7fc0_0001), // NaN payload int -> same bits
        (0x8000_0000u32 as i32, 0x8000_0000), // MIN int -> -0.0f bits
    ];
    for (i, f_bits) in cases32 {
        let c = proc.add_const32(Origin::NONE, i);
        let id = proc.add_bitwise_cast(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("cast folds") {
            Folded::F32(x) => assert_eq!(x.to_bits(), f_bits, "I32->F32({i})"),
            other => panic!("{other:?}"),
        }
        let c = proc.add_const_float(Origin::NONE, f32::from_bits(f_bits));
        let id = proc.add_bitwise_cast(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("cast folds") {
            Folded::I32(x) => assert_eq!(x, i, "F32->I32({f_bits:08x})"),
            other => panic!("{other:?}"),
        }
    }
    // Non-constant child: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let id = proc.add_bitwise_cast(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- PurifyNaN through the SSA representation ----

#[test]
fn purify_nan_validates_float_only_type_and_origin() {
    let mut proc = Procedure::new();
    let d = proc.add_const_double(Origin::bytecode(2600), f64::NAN);
    let id = proc.add_purify_nan(Origin::bytecode(2601), d).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::PurifyNaN);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Double);
    assert_eq!(v.origin().bytecode_index(), Some(2601));
    let f = proc.add_const_float(Origin::NONE, f32::NAN);
    let id = proc.add_purify_nan(Origin::NONE, f).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Float);
    // Int child rejected (B3Validate: type must be float).
    let i = proc.add_const32(Origin::NONE, 1);
    assert!(matches!(
        proc.add_purify_nan(Origin::NONE, i),
        Err(ValueError::BadType {
            opcode: Opcode::PurifyNaN,
            ..
        })
    ));
}

#[test]
fn purify_nan_builder_rejects_wrong_opcode_in_all_builds() {
    // Specialized builder with a non-PurifyNaN opcode is rejected in every build
    // (release-check analogue of the pinned constructor).
    let mut proc = Procedure::new();
    let c = proc.add_const_double(Origin::NONE, f64::NAN);
    assert!(matches!(
        proc.add_purify_nan_opcode(Opcode::Neg, Origin::NONE, c),
        Err(ValueError::BadType {
            opcode: Opcode::Neg,
            ..
        })
    ));
    assert!(matches!(
        proc.add_purify_nan_opcode(Opcode::Abs, Origin::NONE, c),
        Err(ValueError::BadType {
            opcode: Opcode::Abs,
            ..
        })
    ));
}

#[test]
fn purify_nan_folds_nan_to_pure_nan_and_passes_through_rest() {
    let mut proc = Procedure::new();
    // Double: any NaN (incl. payload/signaling variants) -> PNaN 0x7ff8000000000000.
    let nan_cases: [u64; 4] = [
        0x7ff8_0000_0000_0000,
        0x7ff0_0000_0000_0001, // signaling NaN payload
        0xfff8_0000_0000_0001, // negative NaN payload
        0xffff_ffff_ffff_ffff, // impure NaN (all mantissa bits)
    ];
    for bits in nan_cases {
        let c = proc.add_const_double(Origin::NONE, f64::from_bits(bits));
        let id = proc.add_purify_nan(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("purify folds") {
            Folded::F64(x) => {
                assert_eq!(x.to_bits(), super::P_NAN_BITS, "PurifyNaN64({bits:016x})")
            }
            other => panic!("{other:?}"),
        }
    }
    // Non-NaN values pass through bit-exact: +0, -0, ±Inf, ordinary.
    let pass_cases: [u64; 5] = [
        0x0000_0000_0000_0000,
        0x8000_0000_0000_0000,
        0x7ff0_0000_0000_0000,
        0xfff0_0000_0000_0000,
        0x3ff0_0000_0000_0000,
    ];
    for bits in pass_cases {
        let c = proc.add_const_double(Origin::NONE, f64::from_bits(bits));
        let id = proc.add_purify_nan(Origin::NONE, c).unwrap();
        match proc.fold_binary(id).expect("purify folds") {
            Folded::F64(x) => assert_eq!(x.to_bits(), bits, "PurifyNaN64 passthrough({bits:016x})"),
            other => panic!("{other:?}"),
        }
    }
    // Float: NaN -> 0x7fc00000; passthrough for -0 etc.
    let c = proc.add_const_float(Origin::NONE, f32::from_bits(0xffc0_0001));
    let id = proc.add_purify_nan(Origin::NONE, c).unwrap();
    match proc.fold_binary(id).unwrap() {
        Folded::F32(x) => assert_eq!(x.to_bits(), 0x7fc0_0000),
        other => panic!("{other:?}"),
    }
    let c = proc.add_const_float(Origin::NONE, -0.0f32);
    let id = proc.add_purify_nan(Origin::NONE, c).unwrap();
    match proc.fold_binary(id).unwrap() {
        Folded::F32(x) => assert_eq!(x.to_bits(), (-0.0f32).to_bits(), "-0 preserved"),
        other => panic!("{other:?}"),
    }
    // Non-constant child: no fold.
    let cd = proc.add_const_double(Origin::NONE, f64::NAN);
    let idd = proc.add_identity(Origin::NONE, cd).unwrap();
    let id = proc.add_purify_nan(Origin::NONE, idd).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- SExt8 / SExt16 through the SSA representation ----

#[test]
fn sext8_16_validate_int32_child_and_result_type_and_origin() {
    let mut proc = Procedure::new();
    let c = proc.add_const32(Origin::bytecode(2800), 0x1234);
    for op in [Opcode::SExt8, Opcode::SExt16] {
        let id = proc.add_sext(op, Origin::bytecode(2801), c).unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), op);
        assert_eq!(v.num_children(), 1);
        assert_eq!(v.ty(), Type::Int32, "SExt8/SExt16 produce Int32");
        assert_eq!(v.origin().bytecode_index(), Some(2801));
    }
    // Wrong-type cases: Int64 and Float/Double children rejected.
    let i64v = proc.add_const64(Origin::NONE, 1);
    assert!(matches!(
        proc.add_sext8(Origin::NONE, i64v),
        Err(ValueError::BadType {
            opcode: Opcode::SExt8,
            ..
        })
    ));
    let f = proc.add_const_float(Origin::NONE, 1.0);
    assert!(matches!(
        proc.add_sext16(Origin::NONE, f),
        Err(ValueError::BadType {
            opcode: Opcode::SExt16,
            ..
        })
    ));
    let d = proc.add_const_double(Origin::NONE, 1.0);
    assert!(matches!(
        proc.add_sext8(Origin::NONE, d),
        Err(ValueError::BadType {
            opcode: Opcode::SExt8,
            ..
        })
    ));
}

#[test]
fn sext8_16_fold_edges() {
    let mut proc = Procedure::new();
    // SExt8: low 8 bits sign-extended. SExt16: low 16 bits.
    let cases: [(i32, i32, i32); 8] = [
        (0x80, i8::MIN as i32, 0x80), // 0x80 -> -128 (sext8), 0x80 (sext16)
        (0xff, -1, 0xff),             // 0xff: sext8 -> -1, sext16 -> 255
        (0x7f, 127, 0x7f),
        (0x1234, 0x34, 0x1234),
        (0xffff_ff80u32 as i32, i8::MIN as i32, -128),
        (i32::MIN, 0, 0),             // low bits zero -> 0 both
        (i32::MAX, -1, -1),           // 0x7fffffff: low16 = 0xffff -> -1
        (0x8000, 0, i16::MIN as i32), // 0x8000: sext8 low byte 0 -> 0; sext16 -> -32768
    ];
    for (v, s8, s16) in cases {
        let c = proc.add_const32(Origin::NONE, v);
        let i8id = proc.add_sext8(Origin::NONE, c).unwrap();
        let i16id = proc.add_sext16(Origin::NONE, c).unwrap();
        assert_eq!(proc.fold_binary(i8id), Some(Folded::I32(s8)), "SExt8({v})");
        assert_eq!(
            proc.fold_binary(i16id),
            Some(Folded::I32(s16)),
            "SExt16({v})"
        );
    }
    // Non-constant child: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let i64v = arg; // Int64, wrong type for sext -> error
    assert!(proc.add_sext8(Origin::NONE, i64v).is_err());
    let c = proc.add_const32(Origin::NONE, 5);
    let idc = proc.add_identity(Origin::NONE, c).unwrap();
    let id = proc.add_sext16(Origin::NONE, idc).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- UDiv / UMod (unsigned bit-pattern division/remainder) ----

#[test]
fn udiv_umod_validate_int_types_and_never_chill() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(3000), -1);
    let b = proc.add_const32(Origin::bytecode(3001), 3);
    for op in [Opcode::UDiv, Opcode::UMod] {
        let id = proc
            .add_binary(op, false, Origin::bytecode(3002), a, b)
            .unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), op);
        assert_eq!(v.num_children(), 2);
        assert_eq!(v.ty(), Type::Int32);
        assert!(!v.kind().is_chill(), "UDiv/UMod carry no chill bit");
        assert!(!v.kind().has_is_chill(), "UDiv/UMod cannot be chilled");
        assert_eq!(v.origin().bytecode_index(), Some(3002));
    }
    // Int64 works.
    let a64 = proc.add_const64(Origin::NONE, -1);
    let b64 = proc.add_const64(Origin::NONE, 3);
    let id = proc.add_udiv(Origin::NONE, a64, b64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    // Float operands rejected (Int-only).
    let f = proc.add_const_float(Origin::NONE, 1.0);
    assert!(matches!(
        proc.add_udiv(Origin::NONE, f, f),
        Err(ValueError::BadType {
            opcode: Opcode::UDiv,
            ..
        })
    ));
    assert!(matches!(
        proc.add_umod(Origin::NONE, f, f),
        Err(ValueError::BadType {
            opcode: Opcode::UMod,
            ..
        })
    ));
    // Chill bit on UDiv/UMod rejected by the shared constructor rule.
    assert!(std::panic::catch_unwind(|| super::value::Kind::chill(Opcode::UDiv)).is_err());
}

#[test]
fn udiv_umod_fold_unsigned_semantics_and_zero_divisor() {
    let mut proc = Procedure::new();
    // (a, b) Int32: result computed on the u32 bit patterns; x/0 -> 0, x%0 -> 0.
    let cases: [(i32, i32, u32, u32); 7] = [
        (-1, 3, 0xffff_ffff / 3, 0xffff_ffff % 3), // UINT_MAX / 3
        (-1, -1, 1, 0),                            // UINT_MAX / UINT_MAX
        (i32::MIN, 1, 0x8000_0000, 0),             // 0x80000000 / 1
        (i32::MIN, -1, 0, 0x8000_0000),            // 0x80000000 / 0xffffffff = 0, rem = 0x80000000
        (7, 0, 0, 0),                              // zero divisor chilled to 0
        (-8, 0, 0, 0),                             // negative numerator, zero divisor
        (100, 7, 14, 2),
    ];
    for (a, b, udiv, urem) in cases {
        let ca = proc.add_const32(Origin::NONE, a);
        let cb = proc.add_const32(Origin::NONE, b);
        let idu = proc.add_udiv(Origin::NONE, ca, cb).unwrap();
        let idm = proc.add_umod(Origin::NONE, ca, cb).unwrap();
        assert_eq!(
            proc.fold_binary(idu),
            Some(Folded::I32(udiv as i32)),
            "UDiv({a}, {b})"
        );
        assert_eq!(
            proc.fold_binary(idm),
            Some(Folded::I32(urem as i32)),
            "UMod({a}, {b})"
        );
    }
    // Int64 unsigned corners.
    let a = proc.add_const64(Origin::NONE, -1);
    let b = proc.add_const64(Origin::NONE, 0);
    let id = proc.add_udiv(Origin::NONE, a, b).unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I64(0)));
    let id = proc.add_umod(Origin::NONE, a, b).unwrap();
    assert_eq!(proc.fold_binary(id), Some(Folded::I64(0)));
    let a = proc.add_const64(Origin::NONE, -1);
    let b = proc.add_const64(Origin::NONE, 10);
    let id = proc.add_udiv(Origin::NONE, a, b).unwrap();
    assert_eq!(
        proc.fold_binary(id),
        Some(Folded::I64((u64::MAX / 10) as i64))
    );
    // Non-constant operand: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let id = proc.add_udiv(Origin::NONE, arg, b).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- Opaque values (folding barrier) through the SSA representation ----

#[test]
fn opaque_validates_non_void_child_type_and_origin() {
    let mut proc = Procedure::new();
    let c = proc.add_const32(Origin::bytecode(3200), 42);
    let id = proc.add_opaque(Origin::bytecode(3201), c).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Opaque);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Int32, "Opaque keeps the child type");
    assert!(v.is_opaque());
    assert_eq!(v.origin().bytecode_index(), Some(3201));
    // Double works too.
    let d = proc.add_const_double(Origin::NONE, 1.5);
    let id = proc.add_opaque(Origin::NONE, d).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Double);
    // Void child rejected (B3Validate: result type must not be Void).
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    assert!(matches!(
        proc.add_opaque(Origin::NONE, ret),
        Err(ValueError::BadType {
            opcode: Opcode::Opaque,
            ..
        })
    ));
}

#[test]
fn opaque_never_folds_through_its_child() {
    let mut proc = Procedure::new();
    // A constant child under Opaque must NOT fold: the pinned source refuses
    // to look through Opaque in constant folding.
    let c = proc.add_const32(Origin::NONE, 42);
    let id = proc.add_opaque(Origin::NONE, c).unwrap();
    assert_eq!(proc.fold_binary(id), None, "Opaque is a folding barrier");
    assert!(proc.value(id).is_opaque());
    // Identity over the same constant DOES fold (contrast case).
    let id2 = proc.add_identity(Origin::NONE, c).unwrap();
    assert_eq!(proc.fold_binary(id2), Some(Folded::I32(42)));
    // Opaque over an arithmetic node also does not fold the node's children.
    let a = proc.add_const32(Origin::NONE, 40);
    let b = proc.add_const32(Origin::NONE, 2);
    let sum = proc.add_add(Origin::NONE, a, b).unwrap();
    let id3 = proc.add_opaque(Origin::NONE, sum).unwrap();
    assert_eq!(proc.fold_binary(id3), None);
    // ...but the inner node itself still folds on its own.
    assert_eq!(proc.fold_binary(sum), Some(Folded::I32(42)));
}

// ---- MulHigh / UMulHigh through the SSA representation ----

#[test]
fn mul_high_validates_int_types_and_never_chill() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(3400), -3);
    let b = proc.add_const32(Origin::bytecode(3401), 7);
    for op in [Opcode::MulHigh, Opcode::UMulHigh] {
        let id = proc.add_mul_high(op, Origin::bytecode(3402), a, b).unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), op);
        assert_eq!(v.num_children(), 2);
        assert_eq!(v.ty(), Type::Int32);
        assert!(!v.kind().is_chill() && !v.kind().has_is_chill());
        assert_eq!(v.origin().bytecode_index(), Some(3402));
    }
    // Int64 too.
    let a64 = proc.add_const64(Origin::NONE, -3);
    let b64 = proc.add_const64(Origin::NONE, 7);
    let id = proc.add_mulhigh(Origin::NONE, a64, b64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    // Float operands rejected (Int-only).
    let f = proc.add_const_float(Origin::NONE, 2.0);
    assert!(matches!(
        proc.add_mulhigh(Origin::NONE, f, f),
        Err(ValueError::BadType {
            opcode: Opcode::MulHigh,
            ..
        })
    ));
    assert!(matches!(
        proc.add_umulhigh(Origin::NONE, f, f),
        Err(ValueError::BadType {
            opcode: Opcode::UMulHigh,
            ..
        })
    ));
    // Chill on MulHigh panics like other non-Div/Mod opcodes.
    assert!(std::panic::catch_unwind(|| super::value::Kind::chill(Opcode::MulHigh)).is_err());
}

#[test]
fn mul_high_folds_signed_and_unsigned_halves() {
    let mut proc = Procedure::new();
    // (a, b, signed_high_i32, unsigned_high_u32) — high word of the 64-bit product.
    let cases32: [(i32, i32, i32, u32); 6] = [
        (i32::MIN, i32::MIN, 0x4000_0000, 0x4000_0000), // MIN*MIN = 2^62, high = 2^30
        (i32::MIN, -1, 0, 0x7fff_ffff), // 0x80000000*0xffffffff = 0x7fffffff80000000
        (-1, -1, 0, 0xffff_fffe),       // 0xffffffff^2 = 0xfffffffe00000001
        (3, 7, 0, 0),                   // 21 < 2^32, both high words 0
        (0x10000, 0x10000, 1, 1),       // 2^32, high 1
        (i32::MAX, i32::MAX, 0x3fff_ffff, 0x3fff_ffff),
    ];
    for (a, b, sh, uh) in cases32 {
        let ca = proc.add_const32(Origin::NONE, a);
        let cb = proc.add_const32(Origin::NONE, b);
        let idh = proc.add_mulhigh(Origin::NONE, ca, cb).unwrap();
        let idu = proc.add_umulhigh(Origin::NONE, ca, cb).unwrap();
        assert_eq!(
            proc.fold_binary(idh),
            Some(Folded::I32(sh)),
            "MulHigh({a}, {b})"
        );
        assert_eq!(
            proc.fold_binary(idu),
            Some(Folded::I32(uh as i32)),
            "UMulHigh({a}, {b})"
        );
    }
    // Int64 corners.
    let a = proc.add_const64(Origin::NONE, i64::MIN);
    let b = proc.add_const64(Origin::NONE, -1);
    let idh = proc.add_mulhigh(Origin::NONE, a, b).unwrap();
    assert_eq!(proc.fold_binary(idh), Some(Folded::I64(0))); // 2^63 high word signed = 0
    let idu = proc.add_umulhigh(Origin::NONE, a, b).unwrap();
    // 2^63 * (2^64-1) = 2^127 - 2^63, high 64 bits = 0x7fffffffffffffff.
    assert_eq!(proc.fold_binary(idu), Some(Folded::I64(i64::MAX)));
    // Non-constant operand: no fold.
    let arg = proc.add_argument_reg(Origin::NONE, Reg::gpr(0).unwrap());
    let c64 = proc.add_const64(Origin::NONE, 5);
    let id = proc.add_mulhigh(Origin::NONE, arg, c64).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- Ctz and Popcount (local extensions; pinned B3 has only Clz) ----

#[test]
fn ctz_popcount_validate_arity_int_type_and_origin() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(1100), 8);
    for op in [Opcode::Ctz, Opcode::Popcount] {
        let id = match op {
            Opcode::Ctz => proc.add_ctz(Origin::bytecode(1101), a).unwrap(),
            _ => proc.add_popcount(Origin::bytecode(1101), a).unwrap(),
        };
        let v = proc.value(id);
        assert_eq!(v.opcode(), op);
        assert_eq!(v.num_children(), 1);
        assert_eq!(v.ty(), Type::Int32, "bit-count keeps the Int32 result type");
        assert_eq!(v.origin().bytecode_index(), Some(1101));
    }
    // Int64 child gives Int64 result.
    let a64 = proc.add_const64(Origin::NONE, 1);
    let id = proc.add_ctz(Origin::NONE, a64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    let id = proc.add_popcount(Origin::NONE, a64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    // Float/Double children rejected (Int-only, like the pinned Clz case).
    let f = proc.add_const_float(Origin::NONE, 1.0);
    let d = proc.add_const_double(Origin::NONE, 1.0);
    for child in [f, d] {
        assert!(matches!(
            proc.add_ctz(Origin::NONE, child),
            Err(ValueError::BadType {
                opcode: Opcode::Ctz,
                ..
            })
        ));
        assert!(matches!(
            proc.add_popcount(Origin::NONE, child),
            Err(ValueError::BadType {
                opcode: Opcode::Popcount,
                ..
            })
        ));
    }
}

#[test]
fn ctz_popcount_fold_32_and_64_including_zero() {
    let mut proc = Procedure::new();
    // (value, ctz, popcount) for Int32, including zero (width) and -1 (0 / 32).
    let cases32: [(i32, i32, i32); 8] = [
        (0, 32, 0),
        (-1, 0, 32),
        (1, 0, 1),
        (2, 1, 1),
        (i32::MIN, 31, 1),
        (0x0000_ffff, 0, 16),
        (0x00ff_ffff, 0, 24),
        (0xaaaa_aaaau32 as i32, 1, 16),
    ];
    for (v, ctz, pc) in cases32 {
        let c = proc.add_const32(Origin::NONE, v);
        let ic = proc.add_ctz(Origin::NONE, c).unwrap();
        let ip = proc.add_popcount(Origin::NONE, c).unwrap();
        assert_eq!(proc.fold_binary(ic), Some(Folded::I32(ctz)), "Ctz32({v})");
        assert_eq!(
            proc.fold_binary(ip),
            Some(Folded::I32(pc)),
            "Popcount32({v})"
        );
    }
    // Int64 boundaries: zero -> 64 / 0 bits, -1 -> 0 / 64, MIN -> 63 / 1.
    let cases64: [(i64, i64, i64); 5] = [
        (0, 64, 0),
        (-1, 0, 64),
        (1, 0, 1),
        (i64::MIN, 63, 1),
        (0x5555_5555_5555_5555u64 as i64, 0, 32),
    ];
    for (v, ctz, pc) in cases64 {
        let c = proc.add_const64(Origin::NONE, v);
        let ic = proc.add_ctz(Origin::NONE, c).unwrap();
        let ip = proc.add_popcount(Origin::NONE, c).unwrap();
        assert_eq!(proc.fold_binary(ic), Some(Folded::I64(ctz)), "Ctz64({v})");
        assert_eq!(
            proc.fold_binary(ip),
            Some(Folded::I64(pc)),
            "Popcount64({v})"
        );
    }
    // Non-constant child: no fold.
    let c5 = proc.add_const32(Origin::NONE, 5);
    let arg = proc.add_identity(Origin::NONE, c5).unwrap();
    let id = proc.add_ctz(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(id), None);
    let id = proc.add_popcount(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- SExt8To64 / SExt16To64 through the SSA representation ----

#[test]
fn sext_to64_validate_int32_child_int64_result_and_origin() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::bytecode(1300), -1);
    for op in [Opcode::SExt8To64, Opcode::SExt16To64] {
        let id = proc.add_sext_to64(op, Origin::bytecode(1301), a).unwrap();
        let v = proc.value(id);
        assert_eq!(v.opcode(), op);
        assert_eq!(v.num_children(), 1);
        assert_eq!(v.ty(), Type::Int64, "SExt*To64 result is Int64");
        assert_eq!(v.origin().bytecode_index(), Some(1301));
    }
    // Convenience constructors agree.
    let id = proc.add_sext8_to64(Origin::NONE, a).unwrap();
    assert_eq!(proc.value(id).opcode(), Opcode::SExt8To64);
    let id = proc.add_sext16_to64(Origin::NONE, a).unwrap();
    assert_eq!(proc.value(id).opcode(), Opcode::SExt16To64);
    // Wrong child types rejected (B3Validate: child must be Int32).
    let a64 = proc.add_const64(Origin::NONE, 1);
    let f = proc.add_const_float(Origin::NONE, 1.0);
    for child in [a64, f] {
        assert!(matches!(
            proc.add_sext8_to64(Origin::NONE, child),
            Err(ValueError::BadType {
                opcode: Opcode::SExt8To64,
                ..
            })
        ));
        assert!(matches!(
            proc.add_sext16_to64(Origin::NONE, child),
            Err(ValueError::BadType {
                opcode: Opcode::SExt16To64,
                ..
            })
        ));
    }
}

#[test]
fn sext_to64_folds_sign_extension_of_const32() {
    let mut proc = Procedure::new();
    // (int32 input, sext8->int64, sext16->int64)
    let cases: [(i32, i64, i64); 8] = [
        (0, 0, 0),
        (0x7f, 0x7f, 0x7f),          // max positive 8/16-bit
        (0x80u32 as i32, -128, 128), // 8-bit sign bit set, 16-bit positive
        (0xffu32 as i32, -1, 255),
        (0x7fff, -1, 0x7fff),          // low byte 0xff sign-extends to -1
        (0x8000u32 as i32, 0, -32768), // low byte 0x00 -> 0; low 16 bits 0x8000 -> -32768
        (0xffffu32 as i32, -1, -1),
        (i32::MIN, 0, 0), // only low 8/16 bits matter
    ];
    for (v, e8, e16) in cases {
        let c = proc.add_const32(Origin::NONE, v);
        let i8 = proc.add_sext8_to64(Origin::NONE, c).unwrap();
        let i16 = proc.add_sext16_to64(Origin::NONE, c).unwrap();
        assert_eq!(
            proc.fold_binary(i8),
            Some(Folded::I64(e8)),
            "SExt8To64({v:#x})"
        );
        assert_eq!(
            proc.fold_binary(i16),
            Some(Folded::I64(e16)),
            "SExt16To64({v:#x})"
        );
    }
    // Non-constant child: no fold.
    let c = proc.add_const32(Origin::NONE, 5);
    let arg = proc.add_identity(Origin::NONE, c).unwrap();
    let id = proc.add_sext8_to64(Origin::NONE, arg).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- EqualOrUnordered (float compare, unordered-or-equal) ----

#[test]
fn equal_or_unordered_validates_float_operands_and_int32_result() {
    let mut proc = Procedure::new();
    let a = proc.add_const_double(Origin::bytecode(1500), 1.5);
    let b = proc.add_const_double(Origin::bytecode(1501), 2.5);
    let id = proc
        .add_equal_or_unordered(Origin::bytecode(1502), a, b)
        .unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::EqualOrUnordered);
    assert_eq!(v.num_children(), 2);
    assert_eq!(v.ty(), Type::Int32, "comparison result is Int32 bool");
    assert!(v.returns_bool());
    assert_eq!(v.origin().bytecode_index(), Some(1502));
    // Float operands work too.
    let fa = proc.add_const_float(Origin::NONE, 0.0);
    let fb = proc.add_const_float(Origin::NONE, -0.0);
    let id = proc.add_equal_or_unordered(Origin::NONE, fa, fb).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int32);
    // Int operands rejected (B3Validate: children must be float).
    let c32a = proc.add_const32(Origin::NONE, 1);
    let c32b = proc.add_const32(Origin::NONE, 1);
    assert!(matches!(
        proc.add_equal_or_unordered(Origin::NONE, c32a, c32b),
        Err(ValueError::BadType {
            opcode: Opcode::EqualOrUnordered,
            ..
        })
    ));
    // Mismatched float widths rejected.
    assert!(matches!(
        proc.add_equal_or_unordered(Origin::NONE, a, fb),
        Err(ValueError::BadType {
            opcode: Opcode::EqualOrUnordered,
            ..
        })
    ));
}

#[test]
fn equal_or_unordered_folds_nan_paths_and_signed_zero() {
    let mut proc = Procedure::new();
    let nan_d = proc.add_const_double(Origin::NONE, f64::NAN);
    let nan_f = proc.add_const_float(Origin::NONE, f32::NAN);
    let one_d = proc.add_const_double(Origin::NONE, 1.0);
    let two_d = proc.add_const_double(Origin::NONE, 2.0);
    let pz_d = proc.add_const_double(Origin::NONE, 0.0);
    let nz_d = proc.add_const_double(Origin::NONE, -0.0);
    let pz_f = proc.add_const_float(Origin::NONE, 0.0);
    let nz_f = proc.add_const_float(Origin::NONE, -0.0);

    // NaN on either side is unordered -> true (both NaN paths).
    for (l, r, expected) in [
        (nan_d, one_d, 1),
        (one_d, nan_d, 1),
        (nan_d, nan_d, 1),
        (nan_f, pz_f, 1),
        // Plain equality.
        (one_d, one_d, 1),
        (one_d, two_d, 0),
        // Signed zero: 0.0 == -0.0 is true (not unordered).
        (pz_d, nz_d, 1),
        (nz_f, pz_f, 1),
    ] {
        let id = proc.add_equal_or_unordered(Origin::NONE, l, r).unwrap();
        assert_eq!(
            proc.fold_binary(id),
            Some(Folded::I32(expected)),
            "EqualOrUnordered"
        );
    }
    // Non-constant operand never folds.
    let arg = proc.add_opaque(Origin::NONE, one_d).unwrap();
    let id = proc
        .add_equal_or_unordered(Origin::NONE, arg, two_d)
        .unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

// ---- FramePointer and Nop through the SSA representation ----

#[test]
fn frame_pointer_is_childless_int64_symbolic_and_pure() {
    let mut proc = Procedure::new();
    let id = proc.add_frame_pointer(Origin::bytecode(1700));
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::FramePointer);
    assert_eq!(v.num_children(), 0, "B3Validate: no children");
    assert_eq!(v.ty(), Type::Int64, "typeFor returns pointerType()");
    assert_eq!(v.origin().bytecode_index(), Some(1700));
    assert!(!v.exits_sideways());
    assert!(!v.is_free(), "pinned isFree() does not list FramePointer");
    assert!(v.is_pure(), "reads nothing, writes nothing");
    // Explicit non-folding: no constant exists to fold to.
    assert_eq!(proc.fold_binary(id), None);
    // A child is rejected by arity validation.
    let c = proc.add_const32(Origin::NONE, 1);
    assert!(matches!(
        super::value::num_children_for_kind(Kind::new(Opcode::FramePointer), 1),
        Err(ValueError::BadChildCount {
            opcode: Opcode::FramePointer,
            ..
        })
    ));
    let _ = c;
}

#[test]
fn nop_is_childless_void_free_and_never_folds() {
    let mut proc = Procedure::new();
    let id = proc.add_nop(Origin::bytecode(1710));
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Nop);
    assert_eq!(v.num_children(), 0, "B3Validate: no children");
    assert_eq!(v.ty(), Type::Void, "typeFor returns Void");
    assert_eq!(v.origin().bytecode_index(), Some(1710));
    assert!(!v.exits_sideways());
    assert!(v.is_free(), "pinned isFree() lists Nop");
    assert!(v.is_pure());
    assert_eq!(proc.fold_binary(id), None, "Nop never constant-folds");
    // A child is rejected by arity validation.
    assert!(matches!(
        super::value::num_children_for_kind(Kind::new(Opcode::Nop), 1),
        Err(ValueError::BadChildCount {
            opcode: Opcode::Nop,
            ..
        })
    ));
}

#[test]
fn frame_pointer_and_nop_do_not_disturb_neighbors() {
    let mut proc = Procedure::new();
    // A FramePointer used as an Opaque child keeps Int64 and blocks folding.
    let fp = proc.add_frame_pointer(Origin::NONE);
    let op = proc.add_opaque(Origin::NONE, fp).unwrap();
    assert_eq!(proc.value(op).ty(), Type::Int64);
    assert_eq!(proc.fold_binary(op), None);
    // Nop sits between foldable values without affecting them.
    let a = proc.add_const32(Origin::NONE, 20);
    let b = proc.add_const32(Origin::NONE, 22);
    let _nop = proc.add_nop(Origin::NONE);
    let sum = proc.add_add(Origin::NONE, a, b).unwrap();
    assert_eq!(proc.fold_binary(sum), Some(Folded::I32(42)));
}

// ---- Bare Check side-exit through the SSA representation ----

#[test]
fn check_validates_int_predicate_void_result_and_effects() {
    let mut proc = Procedure::new();
    let cond = proc.add_const32(Origin::bytecode(1900), 1);
    let id = proc.add_check(Origin::bytecode(1901), cond).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Check);
    assert_eq!(v.num_children(), 1, "exactly the predicate");
    assert_eq!(v.ty(), Type::Void, "Check result is Void");
    assert_eq!(v.origin().bytecode_index(), Some(1901));
    assert!(v.exits_sideways(), "Effects::forCheck() sets exitsSideways");
    assert!(v.reads_top_on_exit());
    assert!(!v.is_free(), "pinned isFree() does not list Check");
    assert!(!v.is_pure());
    // Int64 predicate works too.
    let c64 = proc.add_const64(Origin::NONE, 0);
    let id = proc.add_check(Origin::NONE, c64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Void);
    // Float/Double predicate rejected (B3Validate: child(0) must be Int).
    let f = proc.add_const_float(Origin::NONE, 1.0);
    let d = proc.add_const_double(Origin::NONE, 1.0);
    for child in [f, d] {
        assert!(matches!(
            proc.add_check(Origin::NONE, child),
            Err(ValueError::BadType {
                opcode: Opcode::Check,
                ..
            })
        ));
    }
    // Zero children rejected (B3Validate: numChildren >= 1).
    assert!(matches!(
        super::value::num_children_for_kind(Kind::new(Opcode::Check), 0),
        Err(ValueError::BadChildCount {
            opcode: Opcode::Check,
            ..
        })
    ));
}

#[test]
fn check_folds_conservatively_for_constants_and_unknown() {
    use super::procedure::CheckFold;
    let mut proc = Procedure::new();
    // Constant zero predicate: exit never taken (pinned isLikeZero -> Nop).
    let z32 = proc.add_const32(Origin::NONE, 0);
    let id = proc.add_check(Origin::NONE, z32).unwrap();
    assert_eq!(proc.fold_check(id), Some(CheckFold::NeverExits));
    let z64 = proc.add_const64(Origin::NONE, 0);
    let id = proc.add_check(Origin::NONE, z64).unwrap();
    assert_eq!(proc.fold_check(id), Some(CheckFold::NeverExits));
    // Constant non-zero predicate: exit always taken.
    let nz = proc.add_const32(Origin::NONE, -5);
    let id = proc.add_check(Origin::NONE, nz).unwrap();
    assert_eq!(proc.fold_check(id), Some(CheckFold::AlwaysExits));
    // fold_binary never folds a Check to a value.
    assert_eq!(proc.fold_binary(id), None);
    // Unknown non-constant predicate (Opaque-wrapped const): conservatively
    // unknown — the side-exit must stay.
    let c = proc.add_const32(Origin::NONE, 1);
    let hidden = proc.add_opaque(Origin::NONE, c).unwrap();
    let id = proc.add_check(Origin::NONE, hidden).unwrap();
    assert_eq!(proc.fold_check(id), Some(CheckFold::Unknown));
    assert_eq!(proc.fold_binary(id), None);
}

// ---- Depend (invisible dependency) through the SSA representation ----

#[test]
fn depend_validates_int_child_same_type_result_and_origin() {
    let mut proc = Procedure::new();
    let p = proc.add_const32(Origin::bytecode(2200), 9);
    let id = proc.add_depend(Origin::bytecode(2201), p).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Depend);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Int32, "Depend keeps the phantom's type");
    assert_eq!(v.origin().bytecode_index(), Some(2201));
    // Int64 phantom gives Int64 result.
    let p64 = proc.add_const64(Origin::NONE, 9);
    let id = proc.add_depend(Origin::NONE, p64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    // Float/Double phantom rejected (B3Validate: result must be Int).
    let f = proc.add_const_float(Origin::NONE, 1.0);
    let d = proc.add_const_double(Origin::NONE, 1.0);
    for child in [f, d] {
        assert!(matches!(
            proc.add_depend(Origin::NONE, child),
            Err(ValueError::BadType {
                opcode: Opcode::Depend,
                ..
            })
        ));
    }
}

#[test]
fn depend_effects_and_never_folds_to_zero() {
    let mut proc = Procedure::new();
    let p = proc.add_const32(Origin::NONE, 0);
    let id = proc.add_depend(Origin::NONE, p).unwrap();
    let v = proc.value(id);
    // Depend has a DATA edge via its operand, not a controlDependent effect
    // (pinned constantEffectsForOpcode sets controlDependent only for
    // Div/UDiv/Mod/UMod in this scalar subset).
    assert!(
        !v.control_dependent(),
        "Depend is data-dependent, not control-dependent"
    );
    assert_eq!(v.child(0), p, "the phantom operand edge is intact");
    assert!(!v.exits_sideways());
    assert!(!v.is_free(), "pinned isFree() does not list Depend");
    // Conservative non-folding: even a constant-zero phantom must NOT fold
    // to 0 (the pinned source forbids relying on Depend == $0).
    assert_eq!(
        proc.fold_binary(id),
        None,
        "Depend is preserved, not folded"
    );
    // Unknown phantom: also preserved.
    let c5 = proc.add_const32(Origin::NONE, 5);
    let hidden = proc.add_opaque(Origin::NONE, c5).unwrap();
    let id = proc.add_depend(Origin::NONE, hidden).unwrap();
    assert_eq!(proc.fold_binary(id), None);
    // ...but the phantom itself still folds independently.
    assert_eq!(proc.fold_binary(p), Some(Folded::I32(0)));
}

#[test]
fn control_dependent_flags_match_pinned_scalar_subset() {
    let mut proc = Procedure::new();
    let a = proc.add_const32(Origin::NONE, 6);
    let b = proc.add_const32(Origin::NONE, 3);
    // controlDependent: exactly Div/UDiv/Mod/UMod in this scalar subset.
    for op in [Opcode::Div, Opcode::Mod, Opcode::UDiv, Opcode::UMod] {
        let id = match op {
            Opcode::UDiv => proc.add_udiv(Origin::NONE, a, b).unwrap(),
            Opcode::UMod => proc.add_umod(Origin::NONE, a, b).unwrap(),
            _ => proc.add_binary(op, true, Origin::NONE, a, b).unwrap(),
        };
        assert!(
            proc.value(id).control_dependent(),
            "{op:?} must be controlDependent"
        );
    }
    // Everything else supported here is NOT controlDependent — including
    // Depend (data edge only) and Check (exitsSideways, not controlDependent
    // in constantEffectsForOpcode; forCheck sets exitsSideways + reads).
    for (id, name) in [
        (proc.add_depend(Origin::NONE, a).unwrap(), "Depend"),
        (proc.add_add(Origin::NONE, a, b).unwrap(), "Add"),
        (proc.add_mul(Origin::NONE, a, b).unwrap(), "Mul"),
        (proc.add_clz(Origin::NONE, a).unwrap(), "Clz"),
        (proc.add_check(Origin::NONE, a).unwrap(), "Check"),
        (proc.add_frame_pointer(Origin::NONE), "FramePointer"),
        (proc.add_nop(Origin::NONE), "Nop"),
    ] {
        assert!(
            !proc.value(id).control_dependent(),
            "{name} must not be controlDependent"
        );
    }
}

// ---- Oops terminal node through the SSA representation ----

#[test]
fn oops_is_childless_void_terminal_and_never_folds() {
    let mut proc = Procedure::new();
    let id = proc.add_oops(Origin::bytecode(2400));
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Oops);
    assert_eq!(v.num_children(), 0, "B3Validate: no children");
    assert_eq!(v.ty(), Type::Void, "typeFor returns Void");
    assert_eq!(v.origin().bytecode_index(), Some(2400));
    assert!(v.is_terminal(), "constantEffectsForOpcode sets terminal");
    assert!(!v.exits_sideways(), "terminal, not a side-exit");
    assert!(!v.is_free() && !v.is_pure());
    assert_eq!(proc.fold_binary(id), None, "Oops never folds");
    // A child is rejected by arity validation.
    assert!(matches!(
        super::value::num_children_for_kind(Kind::new(Opcode::Oops), 1),
        Err(ValueError::BadChildCount {
            opcode: Opcode::Oops,
            ..
        })
    ));
}

#[test]
fn terminal_query_covers_return_and_oops_only() {
    let mut proc = Procedure::new();
    let r = proc.add_return(Origin::bytecode(2410), None).unwrap();
    let o = proc.add_oops(Origin::bytecode(2411));
    assert!(proc.value(r).is_terminal(), "Return is terminal");
    assert!(proc.value(o).is_terminal(), "Oops is terminal");
    // Non-terminals in the supported set.
    let c = proc.add_const32(Origin::NONE, 1);
    let add = proc.add_add(Origin::NONE, c, c).unwrap();
    let chk = proc.add_check(Origin::NONE, c).unwrap();
    let nop = proc.add_nop(Origin::NONE);
    for id in [c, add, chk, nop] {
        assert!(
            !proc.value(id).is_terminal(),
            "{:?} is not terminal",
            proc.value(id).opcode()
        );
    }
    // Check exits sideways but is NOT terminal (pinned effects are distinct).
    assert!(proc.value(chk).exits_sideways());
    assert!(!proc.value(chk).is_terminal());
}
