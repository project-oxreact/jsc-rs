// SPDX-License-Identifier: BSD-3-Clause

use super::DecimalFractionSyntax::{AllowsEmpty, RequiresDigit};
use super::{ScannedDecimalNumber, scan_decimal_number};

// Exercise the same ASCII cases in both representations and both modes.
fn check(text: &str, expected: Option<(usize, u64, i64, usize)>) {
    let bytes = text.as_bytes();
    let wide: Vec<_> = text.encode_utf16().collect();
    let split = bytes.iter().take_while(|c| c.is_ascii_digit()).count();
    let integer = if split == 0 {
        0
    } else {
        text[..split].parse().unwrap()
    };
    let expected = expected.map(
        |(end, mantissa, exponent, digit_count)| ScannedDecimalNumber {
            end,
            mantissa,
            exponent,
            digit_count,
        },
    );
    for mode in [RequiresDigit, AllowsEmpty] {
        assert_eq!(
            scan_decimal_number(bytes, 0, split, bytes.len(), integer, mode),
            expected,
            "{text} {mode:?}"
        );
        assert_eq!(
            scan_decimal_number(&wide, 0, split, wide.len(), integer, mode),
            expected,
            "{text} {mode:?}"
        );
    }
}

#[test]
fn empty_fraction_needs_an_integer_and_allows_empty() {
    for text in ["1.", "1.e5", "1.E+5"] {
        let wide: Vec<_> = text.encode_utf16().collect();
        let expected = ScannedDecimalNumber {
            end: text.len(),
            mantissa: 1,
            exponent: if text == "1." { 0 } else { 5 },
            digit_count: 1,
        };
        for (syntax, result) in [(RequiresDigit, None), (AllowsEmpty, Some(expected))] {
            assert_eq!(
                scan_decimal_number(text.as_bytes(), 0, 1, text.len(), 1, syntax),
                result
            );
            assert_eq!(
                scan_decimal_number(&wide, 0, 1, wide.len(), 1, syntax),
                result
            );
        }
    }
    check(".", None);
    check(".e1", None);
    check(".5", Some((2, 5, -1, 1)));
}

#[test]
fn trusts_integer_and_respects_absolute_bounds() {
    let text = b"-12.345e-7";
    // The caller's value wins, and the scan cannot see the exponent.
    assert_eq!(
        scan_decimal_number(text, 1, 3, 7, 42, RequiresDigit),
        Some(ScannedDecimalNumber {
            end: 7,
            mantissa: 42345,
            exponent: -3,
            digit_count: 5,
        })
    );
    let wide: Vec<_> = text.iter().copied().map(u16::from).collect();
    assert_eq!(
        scan_decimal_number(&wide, 1, 3, 10, 12, RequiresDigit),
        Some(ScannedDecimalNumber {
            end: 10,
            mantissa: 12345,
            exponent: -10,
            digit_count: 5,
        })
    );
    for (start, split, end) in [(4, 3, 7), (1, 8, 7), (1, 3, usize::MAX)] {
        assert_eq!(
            scan_decimal_number(text, start, split, end, 12, AllowsEmpty),
            None
        );
    }
    // No validation of the caller's prefix, even when it is empty.
    check("", Some((0, 0, 0, 0)));
    check("e3", Some((2, 0, 3, 0)));
}

#[test]
fn leaves_separators_suffixes_and_terminators_to_caller() {
    check("123n", Some((3, 123, 0, 3)));
    check("1_000", Some((1, 1, 0, 1)));
    check("0.05_2", Some((4, 5, -2, 3)));
    check("03.50e+2n", Some((8, 350, 0, 4)));
    check("1.2\0e3", Some((3, 12, -1, 2)));
}

#[test]
fn explicit_exponent_requires_digits_and_has_an_exclusive_bound() {
    for text in [
        "1e",
        "1e+",
        ".5E-",
        "1.2e_x",
        "0e100000",
        "1.0E-100000",
        "1e000100001",
    ] {
        check(text, None);
    }
    check("1e+00099999", Some((11, 1, 99999, 1)));
    check(".50E-99999", Some((10, 50, -100001, 2)));
}

#[test]
fn digit_limit_counts_leading_zeros_until_the_limit_is_exceeded() {
    check(
        "9999999999999999999",
        Some((19, 9_999_999_999_999_999_999, 0, 19)),
    );
    check("00000000000000000000", None);
    check("1.0000000000000000000", None);
    check("0.000000000000000001", Some((20, 1, -18, 19)));
    check("0.0000000000000000001", Some((21, 1, -19, 1)));
    check("0.0000000000000000000e7", Some((23, 0, -12, 0)));
    check(
        "0.1234567890123456789",
        Some((21, 1_234_567_890_123_456_789, -19, 19)),
    );
    check("0.012345678901234567890", None);
    check("9.999999999999999999999999999999999999999", None);
}

#[test]
fn packed_fraction_stops_at_each_byte_in_a_chunk() {
    let digits = "1234567890123456789";
    for count in 1..=digits.len() {
        let prefix = &digits[..count];
        let text = format!(".{prefix}e+2,00000000");
        check(
            &text,
            Some((count + 4, prefix.parse().unwrap(), 2 - count as i64, count)),
        );
    }
}

#[test]
fn non_ascii_units_cannot_alias_digits_or_exponent_markers() {
    for unit in [0x00ff, 0x0133, 0x0165, 0xd835, 0xff10] {
        for tail in [0, 8] {
            let mut text: Vec<_> = "1.23".encode_utf16().collect();
            text.push(unit);
            text.extend_from_slice(&[0x34; 8][..tail]);
            assert_eq!(
                scan_decimal_number(&text, 0, 1, text.len(), 1, RequiresDigit),
                Some(ScannedDecimalNumber {
                    end: 4,
                    mantissa: 123,
                    exponent: -2,
                    digit_count: 3,
                })
            );
        }
    }
}
