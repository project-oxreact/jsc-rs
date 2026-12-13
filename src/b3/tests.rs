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
