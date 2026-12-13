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
    CompactData, CompactDisplay, CompactRecord, CurrencyData, CurrencyDisplay, CurrencyPosition,
    CurrencySign, Notation, NumberFormat, NumberFormatData, NumberFormatOptions, NumberInput,
    NumberSymbols, OptionKey, OptionSource, OptionValue, PartType, PluralCategory, PluralFixture,
    PluralRangeRecord, PluralRuleRecord, PluralRules, PluralType, RangeSource, RoundingMode,
    RoundingPriority, SignDisplay, Style, TrailingZeroDisplay, UnitData, UnitDisplay, UnitPosition,
    UseGrouping,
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
fn range_corpus_keeps_sources_and_approximation() {
    let format = NumberFormat::new(base()).unwrap();
    let cases = [
        (1.0, 3.0, "1\u{2013}3"),
        (1000.0, 2000.0, "1,000\u{2013}2,000"),
        (-0.0, 0.0, "-0\u{2013}0"),
        (f64::INFINITY, f64::INFINITY, "~\u{221e}"),
    ];
    for (start, end, expected) in cases {
        assert_eq!(
            format
                .format_range(NumberInput::Number(start), NumberInput::Number(end))
                .unwrap(),
            expected
        );
    }

    let rounded = NumberFormat::new(options(|options| {
        options.minimum_fraction_digits = Some(2);
        options.maximum_fraction_digits = Some(2);
    }))
    .unwrap();
    let parts = rounded
        .format_range_to_parts(NumberInput::Number(1.001), NumberInput::Number(1.002))
        .unwrap();
    assert_eq!(
        parts.first().unwrap().part.kind,
        PartType::ApproximatelySign
    );
    assert!(parts.iter().all(|part| part.source == RangeSource::Shared));

    assert!(
        format
            .format_range(NumberInput::Number(f64::NAN), NumberInput::Number(1.0))
            .is_err()
    );
}

fn usd_data() -> NumberFormatData {
    NumberFormatData {
        currency: Some(CurrencyData {
            code: String::from("USD"),
            symbol: String::from("$"),
            formal_symbol: String::from("US$"),
            narrow_symbol: String::from("$"),
            name: String::from("US dollars"),
            digits: 2,
            position: CurrencyPosition::Prefix,
            accounting_prefix: String::from("("),
            accounting_suffix: String::from(")"),
        }),
        unit: Some(UnitData {
            numerator: String::from("meter"),
            denominator: Some(String::from("second")),
            short: String::from(" m/s"),
            narrow: String::from(" m/s"),
            long: String::from(" meters per second"),
            position: UnitPosition::Suffix,
        }),
        compact: Some(CompactData {
            records: vec![
                CompactRecord {
                    exponent: 3,
                    short: String::from("K"),
                    long: String::from(" thousand"),
                },
                CompactRecord {
                    exponent: 6,
                    short: String::from("M"),
                    long: String::from(" million"),
                },
            ],
        }),
    }
}

#[test]
fn explicit_currency_unit_and_compact_corpus() {
    let data = usd_data();
    data.validate().unwrap();

    let currency = NumberFormat::with_data(
        options(|options| {
            options.style = Some(Style::Currency);
            options.currency_sign = Some(CurrencySign::Accounting);
        }),
        NumberSymbols::en_us(),
        data.clone(),
    )
    .unwrap();
    assert_eq!(
        currency.format(NumberInput::Number(-1234.5)).unwrap(),
        "($1,234.50)"
    );
    assert_eq!(
        currency
            .format_range(NumberInput::Number(-1.5), NumberInput::Number(1.5))
            .unwrap(),
        "($1.50)\u{2013}$1.50"
    );
    let code = NumberFormat::with_data(
        options(|options| {
            options.style = Some(Style::Currency);
            options.currency_display = Some(CurrencyDisplay::Code);
        }),
        NumberSymbols::en_us(),
        data.clone(),
    )
    .unwrap();
    assert_eq!(code.format(NumberInput::Number(1.0)).unwrap(), "USD1.00");

    let unit = NumberFormat::with_data(
        options(|options| {
            options.style = Some(Style::Unit);
            options.unit_display = Some(UnitDisplay::Short);
        }),
        NumberSymbols::en_us(),
        data.clone(),
    )
    .unwrap();
    assert_eq!(
        unit.format(NumberInput::Number(299_792_458.0)).unwrap(),
        "299,792,458 m/s"
    );

    let compact = NumberFormat::with_data(
        options(|options| {
            options.notation = Some(Notation::Compact);
            options.compact_display = Some(CompactDisplay::Long);
        }),
        NumberSymbols::en_us(),
        data,
    )
    .unwrap();
    assert_eq!(
        compact.format(NumberInput::Number(1_234_567.0)).unwrap(),
        "1.2 million"
    );
    assert_eq!(
        compact
            .format_range(NumberInput::Number(1000.0), NumberInput::Number(2000.0))
            .unwrap(),
        "1 thousand\u{2013}2 thousand"
    );
}

#[test]
fn plural_operand_and_category_corpus() {
    let fixture = PluralFixture {
        records: vec![
            PluralRuleRecord {
                plural_type: PluralType::Cardinal,
                n: String::from("1"),
                c: 0,
                category: PluralCategory::One,
            },
            PluralRuleRecord {
                plural_type: PluralType::Cardinal,
                n: String::from("1"),
                c: 3,
                category: PluralCategory::Many,
            },
        ],
        default: PluralCategory::Other,
    };
    fixture.validate().unwrap();
    let format = NumberFormat::new(base()).unwrap();
    assert_eq!(
        format
            .resolve_plural(NumberInput::Number(1.0), PluralType::Cardinal, &fixture)
            .unwrap()
            .category,
        PluralCategory::One
    );
    assert_eq!(
        format
            .resolve_plural(NumberInput::Number(2.0), PluralType::Cardinal, &fixture)
            .unwrap()
            .category,
        PluralCategory::Other
    );

    let compact = NumberFormat::with_data(
        options(|options| options.notation = Some(Notation::Compact)),
        NumberSymbols::en_us(),
        usd_data(),
    )
    .unwrap();
    let result = compact
        .resolve_plural(NumberInput::Number(1000.0), PluralType::Cardinal, &fixture)
        .unwrap();
    assert_eq!(result.category, PluralCategory::Many);
    assert_eq!(result.operands.unwrap().c, 3);
}

struct Source {
    values: Vec<(OptionKey, OptionValue)>,
    log: Vec<OptionKey>,
    fail_at: Option<OptionKey>,
}

impl Source {
    fn new(values: Vec<(OptionKey, OptionValue)>) -> Self {
        Self {
            values,
            log: Vec::new(),
            fail_at: None,
        }
    }
}

impl OptionSource for Source {
    fn get(
        &mut self,
        key: OptionKey,
    ) -> Result<Option<OptionValue>, jsc_rs::intl_number_format::NumberFormatError> {
        self.log.push(key);
        if self.fail_at == Some(key) {
            return Err(jsc_rs::intl_number_format::NumberFormatError::InvalidInput(
                "callback failed",
            ));
        }
        Ok(self
            .values
            .iter()
            .find(|(candidate, _)| *candidate == key)
            .map(|(_, value)| value.clone()))
    }
}

#[test]
fn option_source_runs_end_to_end_with_data_fallback() {
    let data = usd_data();

    let mut decimal = Source::new(vec![]);
    let format =
        NumberFormat::from_source(&mut decimal, NumberSymbols::en_us(), data.clone()).unwrap();
    assert_eq!(decimal.log.len(), 18);
    assert_eq!(decimal.log.first(), Some(&OptionKey::Style));
    assert_eq!(decimal.log.last(), Some(&OptionKey::SignDisplay));
    assert!(!decimal.log.contains(&OptionKey::Currency));
    assert_eq!(format.resolved().currency, None);
    assert_eq!(format.format(NumberInput::Number(1.5)).unwrap(), "1.5");

    let mut currency = Source::new(vec![
        (
            OptionKey::Style,
            OptionValue::String(String::from("currency")),
        ),
        (
            OptionKey::CurrencySign,
            OptionValue::String(String::from("accounting")),
        ),
    ]);
    let format =
        NumberFormat::from_source(&mut currency, NumberSymbols::en_us(), data.clone()).unwrap();
    assert_eq!(format.resolved().currency.as_deref(), Some("USD"));
    assert_eq!(format.format(NumberInput::Number(-1.5)).unwrap(), "($1.50)");

    let mut unit = Source::new(vec![(
        OptionKey::Style,
        OptionValue::String(String::from("unit")),
    )]);
    let format = NumberFormat::from_source(&mut unit, NumberSymbols::en_us(), data).unwrap();
    assert_eq!(format.resolved().unit.as_deref(), Some("meter-per-second"));
    assert_eq!(format.format(NumberInput::Number(5.0)).unwrap(), "5 m/s");

    let mut failing = Source::new(vec![]);
    failing.fail_at = Some(OptionKey::RoundingMode);
    assert!(
        NumberFormat::from_source(
            &mut failing,
            NumberSymbols::en_us(),
            NumberFormatData::default()
        )
        .is_err()
    );
    assert_eq!(failing.log.last(), Some(&OptionKey::RoundingMode));
}

fn plural_rules_fixture() -> PluralRules {
    PluralRules {
        cardinal: PluralFixture {
            records: vec![
                PluralRuleRecord {
                    plural_type: PluralType::Cardinal,
                    n: String::from("1"),
                    c: 0,
                    category: PluralCategory::One,
                },
                PluralRuleRecord {
                    plural_type: PluralType::Cardinal,
                    n: String::from("1"),
                    c: 3,
                    category: PluralCategory::Many,
                },
            ],
            default: PluralCategory::Other,
        },
        ordinal: PluralFixture {
            records: vec![PluralRuleRecord {
                plural_type: PluralType::Ordinal,
                n: String::from("1"),
                c: 0,
                category: PluralCategory::Two,
            }],
            default: PluralCategory::Other,
        },
        ranges: vec![
            PluralRangeRecord {
                plural_type: PluralType::Cardinal,
                start: PluralCategory::One,
                end: PluralCategory::Other,
                category: PluralCategory::Few,
            },
            PluralRangeRecord {
                plural_type: PluralType::Ordinal,
                start: PluralCategory::Two,
                end: PluralCategory::Other,
                category: PluralCategory::Many,
            },
        ],
        range_default: PluralCategory::Other,
    }
}

#[test]
fn plural_rules_run_end_to_end() {
    let rules = plural_rules_fixture();
    rules.validate().unwrap();
    let format = NumberFormat::new(base()).unwrap();

    let single = format
        .resolve_plural(
            NumberInput::Number(1.0),
            PluralType::Cardinal,
            rules.fixture(PluralType::Cardinal),
        )
        .unwrap();
    assert_eq!(single.category, PluralCategory::One);

    let ordinal = format
        .resolve_plural(
            NumberInput::Number(1.0),
            PluralType::Ordinal,
            rules.fixture(PluralType::Ordinal),
        )
        .unwrap();
    assert_eq!(ordinal.category, PluralCategory::Two);

    let range = format
        .resolve_plural_range(
            NumberInput::Number(1.0),
            NumberInput::Number(2.0),
            PluralType::Cardinal,
            &rules,
        )
        .unwrap();
    assert_eq!(range.category, PluralCategory::Few);
    assert_eq!(range.start.category, PluralCategory::One);
    assert_eq!(range.end.category, PluralCategory::Other);

    let compact = NumberFormat::with_data(
        options(|options| options.notation = Some(Notation::Compact)),
        NumberSymbols::en_us(),
        usd_data(),
    )
    .unwrap();
    let compact_result = compact
        .resolve_plural(
            NumberInput::Number(1000.0),
            PluralType::Cardinal,
            rules.fixture(PluralType::Cardinal),
        )
        .unwrap();
    assert_eq!(compact_result.category, PluralCategory::Many);
    assert_eq!(compact_result.operands.unwrap().c, 3);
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
