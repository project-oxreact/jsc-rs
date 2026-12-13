// SPDX-License-Identifier: BSD-3-Clause
//! A small deterministic corpus for the pure Intl.NumberFormat core.
//!
//! The expected strings use only the explicit `NumberSymbols::en_us` fixture
//! (ASCII digits, `.`, `,`, `-`, `+`, `%`, `E`, `∞`, `NaN`). They are not a
//! claim about CLDR data and intentionally avoid locales other than that
//! fixture. The corpus is sized for a bounded central comparison against the
//! pinned native shell; run it with:
//!
//! ```text
//! cargo test --test intl_number_format
//! ```

use jsc_rs::intl_number_format::{
    Notation, NumberFormat, NumberFormatOptions, NumberInput, PartType, RoundingMode,
    RoundingPriority, SignDisplay, Style, TrailingZeroDisplay, UseGrouping,
};

#[derive(Clone)]
enum Input {
    Number(f64),
    BigInt(&'static str),
    Exact {
        negative: bool,
        digits: &'static str,
        exponent: i32,
    },
}

impl Input {
    fn value(&self) -> NumberInput<'_> {
        match *self {
            Self::Number(value) => NumberInput::Number(value),
            Self::BigInt(text) => NumberInput::BigIntDecimal(text),
            Self::Exact {
                negative,
                digits,
                exponent,
            } => NumberInput::ExactDecimal {
                negative,
                digits,
                exponent,
            },
        }
    }
}

struct Case {
    name: &'static str,
    input: Input,
    options: NumberFormatOptions,
    expected: &'static str,
}

fn base() -> NumberFormatOptions {
    NumberFormatOptions::default()
}

fn options(update: impl FnOnce(&mut NumberFormatOptions)) -> NumberFormatOptions {
    let mut options = base();
    update(&mut options);
    options
}

fn corpus() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut push = |name, input, options, expected| {
        cases.push(Case {
            name,
            input,
            options,
            expected,
        })
    };

    push(
        "default integer",
        Input::Number(299_792_458.0),
        base(),
        "299,792,458",
    );
    push(
        "default fraction",
        Input::Number(1234.5678),
        base(),
        "1,234.568",
    );
    push("default zero", Input::Number(0.0), base(), "0");
    push("default negative zero", Input::Number(-0.0), base(), "-0");
    push(
        "default huge",
        Input::Number(1e21),
        base(),
        "1,000,000,000,000,000,000,000",
    );
    push("default tiny", Input::Number(1e-7), base(), "0");
    push(
        "minimum integer digits",
        Input::Number(5.0),
        options(|options| options.minimum_integer_digits = Some(3)),
        "005",
    );
    push(
        "minimum fraction digits",
        Input::Number(1.5),
        options(|options| options.minimum_fraction_digits = Some(2)),
        "1.50",
    );
    push(
        "maximum fraction digits",
        Input::Number(1.5),
        options(|options| options.maximum_fraction_digits = Some(0)),
        "2",
    );
    push(
        "strip if integer",
        Input::Number(1.0),
        options(|options| {
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
            options.trailing_zero_display = Some(TrailingZeroDisplay::StripIfInteger);
        }),
        "1",
    );
    push(
        "significant digits",
        Input::Number(1234.0),
        options(|options| options.maximum_significant_digits = Some(2)),
        "1,200",
    );
    push(
        "minimum significant digits",
        Input::Number(1234.0),
        options(|options| {
            options.minimum_significant_digits = Some(5);
            options.maximum_significant_digits = Some(5);
        }),
        "1,234.0",
    );
    push(
        "more precision",
        Input::Number(1234.5678),
        options(|options| {
            options.minimum_significant_digits = Some(1);
            options.maximum_significant_digits = Some(2);
            options.minimum_fraction_digits = Some(0);
            options.maximum_fraction_digits = Some(5);
            options.rounding_priority = Some(RoundingPriority::MorePrecision);
        }),
        "1,234.5678",
    );
    push(
        "less precision",
        Input::Number(1234.5678),
        options(|options| {
            options.minimum_significant_digits = Some(1);
            options.maximum_significant_digits = Some(2);
            options.minimum_fraction_digits = Some(0);
            options.maximum_fraction_digits = Some(5);
            options.rounding_priority = Some(RoundingPriority::LessPrecision);
        }),
        "1,200",
    );
    push(
        "half expand tie",
        Input::Number(2.5),
        options(|options| options.maximum_fraction_digits = Some(0)),
        "3",
    );
    push(
        "half even tie",
        Input::Number(2.5),
        options(|options| {
            options.maximum_fraction_digits = Some(0);
            options.rounding_mode = Some(RoundingMode::HalfEven);
        }),
        "2",
    );
    push(
        "negative half ceiling tie",
        Input::Number(-2.5),
        options(|options| {
            options.maximum_fraction_digits = Some(0);
            options.rounding_mode = Some(RoundingMode::HalfCeil);
        }),
        "-2",
    );
    push(
        "rounding increment",
        Input::Number(1.234),
        options(|options| {
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
            options.rounding_increment = Some(5);
        }),
        "1.25",
    );
    push(
        "grouping min2 short",
        Input::Number(1234.0),
        options(|options| options.use_grouping = Some(UseGrouping::Min2)),
        "1234",
    );
    push(
        "grouping min2 long",
        Input::Number(12345.0),
        options(|options| options.use_grouping = Some(UseGrouping::Min2)),
        "12,345",
    );
    push(
        "grouping off",
        Input::Number(1234.0),
        options(|options| options.use_grouping = Some(UseGrouping::False)),
        "1234",
    );
    push(
        "sign always positive",
        Input::Number(55.0),
        options(|options| options.sign_display = Some(SignDisplay::Always)),
        "+55",
    );
    push(
        "sign always negative zero",
        Input::Number(-0.0),
        options(|options| options.sign_display = Some(SignDisplay::Always)),
        "-0",
    );
    push(
        "sign negative hides negative zero",
        Input::Number(-0.0),
        options(|options| options.sign_display = Some(SignDisplay::Negative)),
        "0",
    );
    push(
        "percent except zero",
        Input::Number(0.55),
        options(|options| {
            options.style = Some(Style::Percent);
            options.sign_display = Some(SignDisplay::ExceptZero);
        }),
        "+55%",
    );
    push(
        "percent default",
        Input::Number(0.55),
        options(|options| options.style = Some(Style::Percent)),
        "55%",
    );
    push(
        "scientific default",
        Input::Number(987_654_321.0),
        options(|options| options.notation = Some(Notation::Scientific)),
        "9.877E8",
    );
    push(
        "engineering default",
        Input::Number(987_654_321.0),
        options(|options| options.notation = Some(Notation::Engineering)),
        "987.654E6",
    );
    push(
        "scientific carry",
        Input::Number(999_999.0),
        options(|options| {
            options.notation = Some(Notation::Scientific);
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
        }),
        "1.00E6",
    );
    push(
        "scientific negative exponent",
        Input::Number(0.000123),
        options(|options| options.notation = Some(Notation::Scientific)),
        "1.23E-4",
    );
    push(
        "scientific zero",
        Input::Number(0.0),
        options(|options| options.notation = Some(Notation::Scientific)),
        "0E0",
    );
    push("nan", Input::Number(f64::NAN), base(), "NaN");
    push("infinity", Input::Number(f64::INFINITY), base(), "∞");
    push(
        "negative infinity",
        Input::Number(f64::NEG_INFINITY),
        base(),
        "-∞",
    );
    push(
        "bigint",
        Input::BigInt("-1234567890123456789012345678901234567890"),
        base(),
        "-1,234,567,890,123,456,789,012,345,678,901,234,567,890",
    );
    push(
        "exact large decimal carry",
        Input::Exact {
            negative: false,
            digits: "12345678901234567890",
            exponent: -5,
        },
        base(),
        "123,456,789,012,345.679",
    );

    cases
}

#[test]
fn corpus_matches_expected_strings() {
    for case in corpus() {
        let format = NumberFormat::new(case.options).expect(case.name);
        let actual = format.format(case.input.value()).expect(case.name);
        assert_eq!(actual, case.expected, "{}", case.name);
    }
}

#[test]
fn corpus_parts_join_to_the_string() {
    for case in corpus() {
        let format = NumberFormat::new(case.options).expect(case.name);
        let parts = format.format_to_parts(case.input.value()).expect(case.name);
        let joined: String = parts.iter().map(|part| part.value.as_str()).collect();
        assert_eq!(joined, case.expected, "{}", case.name);
    }
}

#[test]
fn representative_part_shapes() {
    let format = NumberFormat::new(base()).unwrap();
    let parts = format.format_to_parts(NumberInput::Number(1234.5)).unwrap();
    let kinds: Vec<PartType> = parts.into_iter().map(|part| part.kind).collect();
    assert_eq!(
        kinds,
        vec![
            PartType::Integer,
            PartType::Group,
            PartType::Integer,
            PartType::Decimal,
            PartType::Fraction,
        ]
    );

    let scientific = NumberFormat::new(options(|options| {
        options.notation = Some(Notation::Scientific);
    }))
    .unwrap();
    let parts = scientific
        .format_to_parts(NumberInput::Number(987_654_321.0))
        .unwrap();
    let kinds: Vec<PartType> = parts.into_iter().map(|part| part.kind).collect();
    assert_eq!(
        kinds,
        vec![
            PartType::Integer,
            PartType::Decimal,
            PartType::Fraction,
            PartType::ExponentSeparator,
            PartType::ExponentInteger,
        ]
    );
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn corpus_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let cases = corpus();
    let formatters: Vec<(NumberFormat, Input)> = cases
        .iter()
        .map(|case| {
            (
                NumberFormat::new(case.options.clone()).expect(case.name),
                case.input.clone(),
            )
        })
        .collect();
    const ROUNDS: usize = 2_000;

    let start = Instant::now();
    for _ in 0..ROUNDS {
        for (format, input) in &formatters {
            black_box(format.format(input.value()).unwrap());
        }
    }
    let elapsed = start.elapsed();
    eprintln!(
        "intl format ns/op: {:.1} over {} cases",
        elapsed.as_nanos() as f64 / (ROUNDS * formatters.len()) as f64,
        formatters.len()
    );
}
