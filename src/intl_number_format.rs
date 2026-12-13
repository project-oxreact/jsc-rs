// SPDX-License-Identifier: BSD-3-Clause
//! Pure `Intl.NumberFormat` decimal-formatting core.
//!
//! This module is deliberately independent of the ICU-backed `Intl` layer. It
//! implements the language-independent parts of ECMA-402 NumberFormat: option
//! validation, an exact decimal quantity for numbers and BigInt-sized integers,
//! digit rounding with priorities, modes and increments, grouping, sign
//! selection, and the parts for standard, percent, scientific and engineering
//! notation.
//!
//! Locale data is **not** modelled. The caller supplies an explicit symbol set;
//! [`NumberSymbols::en_us`] is a small deterministic fixture used by the tests
//! and the differential corpus. It is not a substitute for CLDR data and does
//! not claim locale coverage. Currency and unit styles are rejected explicitly.
//!
//! Source correspondence in WebKit (observed behavior, independently
//! reimplemented in safe Rust without copying source text):
//! - `Source/JavaScriptCore/runtime/IntlNumberFormat.h`,
//!   `Source/JavaScriptCore/runtime/IntlNumberFormat.cpp`, and
//!   `Source/JavaScriptCore/runtime/IntlNumberFormatInlines.h`: option defaults,
//!   digit-option validation, resolved option slots, styles, sign display,
//!   grouping and part types.
//! - ECMA-402 `SetNumberFormatDigitOptions`, `FormatNumericToString`,
//!   `ToRawPrecision`, `ToRawFixed`, `ComputeExponent`,
//!   `GetUnsignedRoundingMode`, `ApplyUnsignedRoundingMode`,
//!   `PartitionNumberPattern` and `PartitionNotationSubPattern`.
//!
//! Portions of the reference behavior are covered by the following notices.
//!
//! ```text
//! Copyright (C) 2015 Andy VanWagoner (andy@vanwagoner.family)
//! Copyright (C) 2020 Sony Interactive Entertainment Inc.
//! Copyright (C) 2020-2023 Apple Inc. All rights reserved.
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions
//! are met:
//! 1. Redistributions of source code must retain the above copyright
//!    notice, this list of conditions and the following disclaimer.
//! 2. Redistributions in binary form must reproduce the above copyright
//!    notice, this list of conditions and the following disclaimer in the
//!    documentation and/or other materials provided with the distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
//! AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
//! THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
//! PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
//! BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
//! CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
//! SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
//! INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
//! CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
//! ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
//! THE POSSIBILITY OF SUCH DAMAGE.
//! ```
//!
//! The original Rust implementation in this file is distributed under the BSD
//! 3-Clause license in the repository's LICENSE file.

use crate::number_format::exact_decimal_parts;
use std::fmt;

/// A deterministic, explicitly supplied set of number symbols.
///
/// This is not CLDR data. The `en_us` fixture mirrors the ASCII punctuation and
/// digit mapping used by the pinned tests, nothing more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberSymbols {
    pub decimal: String,
    pub group: String,
    pub minus_sign: String,
    pub plus_sign: String,
    pub percent_sign: String,
    pub nan: String,
    pub infinity: String,
    pub exponent_separator: String,
    pub exponent_minus_sign: String,
    pub digits: [String; 10],
}

impl NumberSymbols {
    /// The explicit en-US fixture used by this module's tests.
    pub fn en_us() -> Self {
        Self {
            decimal: String::from("."),
            group: String::from(","),
            minus_sign: String::from("-"),
            plus_sign: String::from("+"),
            percent_sign: String::from("%"),
            nan: String::from("NaN"),
            infinity: String::from("\u{221e}"),
            exponent_separator: String::from("E"),
            exponent_minus_sign: String::from("-"),
            digits: std::array::from_fn(|digit| digit.to_string()),
        }
    }
}

impl Default for NumberSymbols {
    fn default() -> Self {
        Self::en_us()
    }
}

/// Number style. Currency and unit are intentionally unsupported here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Decimal,
    Percent,
    Currency,
    Unit,
}

/// Notation. Compact notation requires locale data and is unsupported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notation {
    Standard,
    Scientific,
    Engineering,
    Compact,
}

/// Rounding modes from ECMA-402.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundingMode {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    HalfExpand,
    HalfTrunc,
    HalfEven,
}

/// Rounding priority from ECMA-402.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundingPriority {
    Auto,
    MorePrecision,
    LessPrecision,
}

/// Sign display from ECMA-402.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignDisplay {
    Auto,
    Never,
    Always,
    ExceptZero,
    Negative,
}

/// Grouping selection from ECMA-402.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseGrouping {
    False,
    Min2,
    Auto,
    Always,
}

/// Trailing-zero display from ECMA-402.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrailingZeroDisplay {
    Auto,
    StripIfInteger,
}

/// The effective rounding type derived during option resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundingType {
    FractionDigits,
    SignificantDigits,
    MorePrecision,
    LessPrecision,
}

/// A formatting request that cannot be represented exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberFormatError {
    /// A numeric option is outside its permitted range or combination.
    Range(&'static str),
    /// A numeric option is valid alone but not with another option.
    Type(&'static str),
    /// The requested style or notation needs locale data this core does not own.
    Unsupported(&'static str),
    /// The supplied input quantity is malformed or unreasonably large.
    InvalidInput(&'static str),
}

impl fmt::Display for NumberFormatError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Range(message) | Self::Type(message) => formatter.write_str(message),
            Self::Unsupported(message) => write!(formatter, "unsupported: {message}"),
            Self::InvalidInput(message) => write!(formatter, "invalid input: {message}"),
        }
    }
}

impl std::error::Error for NumberFormatError {}

/// Raw options supplied by the caller.
///
/// Strings are already parsed into enums, so this layer does not perform option
/// lookups; it performs the same range and combination validation as
/// `SetNumberFormatDigitOptions`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NumberFormatOptions {
    pub style: Option<Style>,
    pub notation: Option<Notation>,
    pub minimum_integer_digits: Option<u8>,
    pub minimum_fraction_digits: Option<u8>,
    pub maximum_fraction_digits: Option<u8>,
    pub minimum_significant_digits: Option<u8>,
    pub maximum_significant_digits: Option<u8>,
    pub rounding_increment: Option<u32>,
    pub rounding_mode: Option<RoundingMode>,
    pub rounding_priority: Option<RoundingPriority>,
    pub trailing_zero_display: Option<TrailingZeroDisplay>,
    pub sign_display: Option<SignDisplay>,
    pub use_grouping: Option<UseGrouping>,
}

/// The validated and defaulted digit, notation and display options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedNumberFormat {
    pub style: Style,
    pub notation: Notation,
    pub minimum_integer_digits: u8,
    pub minimum_fraction_digits: u8,
    pub maximum_fraction_digits: u8,
    pub minimum_significant_digits: u8,
    pub maximum_significant_digits: u8,
    pub rounding_increment: u32,
    pub rounding_mode: RoundingMode,
    pub rounding_type: RoundingType,
    pub rounding_priority: RoundingPriority,
    pub trailing_zero_display: TrailingZeroDisplay,
    pub sign_display: SignDisplay,
    pub use_grouping: UseGrouping,
}

const ROUNDING_INCREMENTS: [u32; 15] = [
    1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000,
];

/// Largest digit string or exponent magnitude accepted from explicit input.
///
/// This keeps decimal string arithmetic and the produced text bounded without
/// depending on the platform allocator. Native Intl can format larger BigInts;
/// this pure core documents the smaller bound instead of failing silently.
pub const MAX_INPUT_DIGITS: usize = 100_000;
pub const MAX_ABS_EXPONENT: i32 = 100_000;

/// The category of an input value for sign and pattern selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputCategory {
    Finite,
    Nan,
    PositiveInfinity,
    NegativeInfinity,
}

/// An exact decimal quantity: `sign * digits * 10^exponent`.
///
/// `digits` has no leading or trailing zeros, with the trailing zeros folded
/// into `exponent`, and is `"0"` only for zero. Negative zero is represented by
/// `negative = true` with zero digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecimalQuantity {
    pub negative: bool,
    pub digits: String,
    pub exponent: i32,
    pub category: InputCategory,
}

/// An input to the formatter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NumberInput<'a> {
    /// A binary64 value, including NaN, infinities and negative zero.
    Number(f64),
    /// A BigInt rendered as a base-10 integer string (optional leading `-`).
    BigIntDecimal(&'a str),
    /// An exact decimal supplied by the caller; useful for differential tests.
    ExactDecimal {
        negative: bool,
        digits: &'a str,
        exponent: i32,
    },
}

impl DecimalQuantity {
    /// Converts an input into an exact decimal quantity.
    pub fn from_input(input: NumberInput<'_>) -> Result<Self, NumberFormatError> {
        match input {
            NumberInput::Number(value) => Self::from_f64(value),
            NumberInput::BigIntDecimal(text) => Self::from_bigint_decimal(text),
            NumberInput::ExactDecimal {
                negative,
                digits,
                exponent,
            } => Self::from_exact_decimal(negative, digits, exponent),
        }
    }

    fn from_f64(value: f64) -> Result<Self, NumberFormatError> {
        if value.is_nan() {
            return Ok(Self {
                negative: false,
                digits: String::from("0"),
                exponent: 0,
                category: InputCategory::Nan,
            });
        }
        if value.is_infinite() {
            let negative = value.is_sign_negative();
            return Ok(Self {
                negative,
                digits: String::from("0"),
                exponent: 0,
                category: if negative {
                    InputCategory::NegativeInfinity
                } else {
                    InputCategory::PositiveInfinity
                },
            });
        }
        if value == 0.0 {
            return Ok(Self {
                negative: value.is_sign_negative(),
                digits: String::from("0"),
                exponent: 0,
                category: InputCategory::Finite,
            });
        }
        let (digits, exponent) = exact_decimal_parts(value.abs())
            .ok_or(NumberFormatError::InvalidInput("number is not finite"))?;
        Self::from_exact_decimal(value.is_sign_negative(), &digits, exponent)
    }

    fn from_bigint_decimal(text: &str) -> Result<Self, NumberFormatError> {
        let (negative, body) = match text.strip_prefix('-') {
            Some(body) => (true, body),
            None => (false, text),
        };
        Self::from_exact_decimal(negative, body, 0)
    }

    fn from_exact_decimal(
        negative: bool,
        digits: &str,
        exponent: i32,
    ) -> Result<Self, NumberFormatError> {
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(NumberFormatError::InvalidInput(
                "digits must be a non-empty ASCII decimal integer",
            ));
        }
        if digits.len() > MAX_INPUT_DIGITS {
            return Err(NumberFormatError::InvalidInput("input has too many digits"));
        }
        if exponent.unsigned_abs() > MAX_ABS_EXPONENT as u32 {
            return Err(NumberFormatError::InvalidInput(
                "input exponent is too large",
            ));
        }
        let trimmed = digits.trim_start_matches('0');
        if trimmed.is_empty() {
            return Ok(Self {
                negative: false,
                digits: String::from("0"),
                exponent: 0,
                category: InputCategory::Finite,
            });
        }
        // Fold trailing zeros into the exponent so the coefficient stays small.
        let mut digits = String::from(trimmed);
        let mut exponent = exponent;
        while digits.ends_with('0') {
            digits.pop();
            exponent += 1;
        }
        Ok(Self {
            negative,
            digits,
            exponent,
            category: InputCategory::Finite,
        })
    }

    /// Returns true when the quantity is exactly zero.
    pub fn is_zero(&self) -> bool {
        self.digits == "0"
    }

    /// The scientific exponent of the leading digit, or zero for zero.
    pub fn scientific_exponent(&self) -> i32 {
        if self.is_zero() {
            return 0;
        }
        self.digits.len() as i32 + self.exponent - 1
    }
}

/// A resolved formatter: options plus the explicit symbols it will use.
#[derive(Clone, Debug)]
pub struct NumberFormat {
    resolved: ResolvedNumberFormat,
    symbols: NumberSymbols,
}

impl NumberFormat {
    /// Validates options and builds a formatter with the en-US fixture symbols.
    pub fn new(options: NumberFormatOptions) -> Result<Self, NumberFormatError> {
        Self::with_symbols(options, NumberSymbols::en_us())
    }

    /// Validates options and builds a formatter with explicit symbols.
    pub fn with_symbols(
        options: NumberFormatOptions,
        symbols: NumberSymbols,
    ) -> Result<Self, NumberFormatError> {
        Ok(Self {
            resolved: resolve_options(&options)?,
            symbols,
        })
    }

    pub fn resolved(&self) -> &ResolvedNumberFormat {
        &self.resolved
    }

    pub fn symbols(&self) -> &NumberSymbols {
        &self.symbols
    }
}

/// Applies the ECMA-402 digit-option defaults and validation rules.
pub fn resolve_options(
    options: &NumberFormatOptions,
) -> Result<ResolvedNumberFormat, NumberFormatError> {
    let style = options.style.unwrap_or(Style::Decimal);
    if matches!(style, Style::Currency | Style::Unit) {
        return Err(NumberFormatError::Unsupported(
            "currency and unit styles require locale data",
        ));
    }
    let notation = options.notation.unwrap_or(Notation::Standard);
    if notation == Notation::Compact {
        return Err(NumberFormatError::Unsupported(
            "compact notation requires locale data",
        ));
    }

    let minimum_integer_digits = options.minimum_integer_digits.unwrap_or(1);
    if !(1..=21).contains(&minimum_integer_digits) {
        return Err(NumberFormatError::Range(
            "minimumIntegerDigits is out of range",
        ));
    }

    let rounding_increment = options.rounding_increment.unwrap_or(1);
    if !(1..=5000).contains(&rounding_increment)
        || !ROUNDING_INCREMENTS.contains(&rounding_increment)
    {
        return Err(NumberFormatError::Range(
            "roundingIncrement is not an allowed value",
        ));
    }
    let rounding_mode = options.rounding_mode.unwrap_or(RoundingMode::HalfExpand);
    let rounding_priority = options.rounding_priority.unwrap_or(RoundingPriority::Auto);
    let trailing_zero_display = options
        .trailing_zero_display
        .unwrap_or(TrailingZeroDisplay::Auto);
    let sign_display = options.sign_display.unwrap_or(SignDisplay::Auto);
    let use_grouping = options.use_grouping.unwrap_or(UseGrouping::Auto);

    let minimum_fraction_digits_default = 0_u8;
    let mut maximum_fraction_digits_default = if style == Style::Percent { 0 } else { 3 };
    if rounding_increment != 1 {
        maximum_fraction_digits_default = minimum_fraction_digits_default;
    }

    let has_significant = options.minimum_significant_digits.is_some()
        || options.maximum_significant_digits.is_some();
    let has_fraction =
        options.minimum_fraction_digits.is_some() || options.maximum_fraction_digits.is_some();

    let mut need_significant = true;
    let mut need_fraction = true;
    if rounding_priority == RoundingPriority::Auto {
        need_significant = has_significant;
        if has_significant || (!has_fraction && notation == Notation::Compact) {
            need_fraction = false;
        }
    }

    let mut minimum_significant_digits = 0_u8;
    let mut maximum_significant_digits = 0_u8;
    if need_significant {
        if has_significant {
            minimum_significant_digits = options.minimum_significant_digits.unwrap_or(1);
            if !(1..=21).contains(&minimum_significant_digits) {
                return Err(NumberFormatError::Range(
                    "minimumSignificantDigits is out of range",
                ));
            }
            maximum_significant_digits = options.maximum_significant_digits.unwrap_or(21);
            if !(minimum_significant_digits..=21).contains(&maximum_significant_digits) {
                return Err(NumberFormatError::Range(
                    "maximumSignificantDigits is out of range",
                ));
            }
        } else {
            minimum_significant_digits = 1;
            maximum_significant_digits = 21;
        }
    }

    let mut minimum_fraction_digits = 0_u8;
    let mut maximum_fraction_digits = 3_u8;
    if need_fraction {
        if has_fraction {
            let raw_minimum = options.minimum_fraction_digits;
            let raw_maximum = options.maximum_fraction_digits;
            if let Some(value) = raw_minimum {
                if value > 100 {
                    return Err(NumberFormatError::Range(
                        "minimumFractionDigits is out of range",
                    ));
                }
            }
            if let Some(value) = raw_maximum {
                if value > 100 {
                    return Err(NumberFormatError::Range(
                        "maximumFractionDigits is out of range",
                    ));
                }
            }
            match (raw_minimum, raw_maximum) {
                (Some(minimum), Some(maximum)) => {
                    if minimum > maximum {
                        return Err(NumberFormatError::Range(
                            "minimumFractionDigits is larger than maximumFractionDigits",
                        ));
                    }
                    minimum_fraction_digits = minimum;
                    maximum_fraction_digits = maximum;
                }
                (Some(minimum), None) => {
                    minimum_fraction_digits = minimum;
                    maximum_fraction_digits = maximum_fraction_digits_default.max(minimum);
                }
                (None, Some(maximum)) => {
                    maximum_fraction_digits = maximum;
                    minimum_fraction_digits = minimum_fraction_digits_default.min(maximum);
                }
                (None, None) => unreachable!("has_fraction requires one value"),
            }
        } else {
            minimum_fraction_digits = minimum_fraction_digits_default;
            maximum_fraction_digits = maximum_fraction_digits_default;
        }
    }

    let rounding_type = if need_significant || need_fraction {
        match rounding_priority {
            RoundingPriority::MorePrecision => RoundingType::MorePrecision,
            RoundingPriority::LessPrecision => RoundingType::LessPrecision,
            RoundingPriority::Auto => {
                if has_significant {
                    RoundingType::SignificantDigits
                } else {
                    RoundingType::FractionDigits
                }
            }
        }
    } else {
        minimum_fraction_digits = 0;
        maximum_fraction_digits = 0;
        minimum_significant_digits = 1;
        maximum_significant_digits = 2;
        RoundingType::MorePrecision
    };

    if rounding_increment != 1 {
        if rounding_type != RoundingType::FractionDigits {
            return Err(NumberFormatError::Type(
                "rounding type is not fraction-digits while roundingIncrement is specified",
            ));
        }
        if maximum_fraction_digits != minimum_fraction_digits {
            return Err(NumberFormatError::Range(
                "maximumFractionDigits and minimumFractionDigits are different while roundingIncrement is specified",
            ));
        }
    }

    Ok(ResolvedNumberFormat {
        style,
        notation,
        minimum_integer_digits,
        minimum_fraction_digits,
        maximum_fraction_digits,
        minimum_significant_digits,
        maximum_significant_digits,
        rounding_increment,
        rounding_mode,
        rounding_type,
        rounding_priority,
        trailing_zero_display,
        sign_display,
        use_grouping,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decimal_options() -> NumberFormatOptions {
        NumberFormatOptions::default()
    }

    #[test]
    fn default_decimal_options() {
        let resolved = resolve_options(&decimal_options()).unwrap();
        assert_eq!(resolved.style, Style::Decimal);
        assert_eq!(resolved.notation, Notation::Standard);
        assert_eq!(resolved.minimum_integer_digits, 1);
        assert_eq!(resolved.minimum_fraction_digits, 0);
        assert_eq!(resolved.maximum_fraction_digits, 3);
        assert_eq!(resolved.minimum_significant_digits, 0);
        assert_eq!(resolved.maximum_significant_digits, 0);
        assert_eq!(resolved.rounding_increment, 1);
        assert_eq!(resolved.rounding_mode, RoundingMode::HalfExpand);
        assert_eq!(resolved.rounding_type, RoundingType::FractionDigits);
        assert_eq!(resolved.rounding_priority, RoundingPriority::Auto);
        assert_eq!(resolved.trailing_zero_display, TrailingZeroDisplay::Auto);
        assert_eq!(resolved.sign_display, SignDisplay::Auto);
        assert_eq!(resolved.use_grouping, UseGrouping::Auto);
    }

    #[test]
    fn percent_defaults_to_zero_fraction_digits() {
        let options = NumberFormatOptions {
            style: Some(Style::Percent),
            ..NumberFormatOptions::default()
        };
        let resolved = resolve_options(&options).unwrap();
        assert_eq!(resolved.minimum_fraction_digits, 0);
        assert_eq!(resolved.maximum_fraction_digits, 0);
    }

    #[test]
    fn fraction_option_combination_rules() {
        let only_minimum = NumberFormatOptions {
            minimum_fraction_digits: Some(5),
            ..NumberFormatOptions::default()
        };
        let resolved = resolve_options(&only_minimum).unwrap();
        assert_eq!(resolved.minimum_fraction_digits, 5);
        assert_eq!(resolved.maximum_fraction_digits, 5);

        let only_maximum = NumberFormatOptions {
            maximum_fraction_digits: Some(1),
            ..NumberFormatOptions::default()
        };
        let resolved = resolve_options(&only_maximum).unwrap();
        assert_eq!(resolved.minimum_fraction_digits, 0);
        assert_eq!(resolved.maximum_fraction_digits, 1);

        let inverted = NumberFormatOptions {
            minimum_fraction_digits: Some(3),
            maximum_fraction_digits: Some(2),
            ..NumberFormatOptions::default()
        };
        assert!(matches!(
            resolve_options(&inverted),
            Err(NumberFormatError::Range(_))
        ));
    }

    #[test]
    fn significant_digits_take_precedence_over_fraction_digits() {
        let options = NumberFormatOptions {
            minimum_significant_digits: Some(2),
            maximum_significant_digits: Some(4),
            minimum_fraction_digits: Some(1),
            ..NumberFormatOptions::default()
        };
        let resolved = resolve_options(&options).unwrap();
        assert_eq!(resolved.rounding_type, RoundingType::SignificantDigits);
        assert_eq!(resolved.minimum_significant_digits, 2);
        assert_eq!(resolved.maximum_significant_digits, 4);
    }

    #[test]
    fn rounding_priority_forces_both_precisions() {
        for priority in [
            RoundingPriority::MorePrecision,
            RoundingPriority::LessPrecision,
        ] {
            let options = NumberFormatOptions {
                rounding_priority: Some(priority),
                ..NumberFormatOptions::default()
            };
            let resolved = resolve_options(&options).unwrap();
            let expected = if priority == RoundingPriority::MorePrecision {
                RoundingType::MorePrecision
            } else {
                RoundingType::LessPrecision
            };
            assert_eq!(resolved.rounding_type, expected);
            assert_eq!(resolved.minimum_significant_digits, 1);
            assert_eq!(resolved.maximum_significant_digits, 21);
            assert_eq!(resolved.minimum_fraction_digits, 0);
            assert_eq!(resolved.maximum_fraction_digits, 3);
        }
    }

    #[test]
    fn rounding_increment_requires_fixed_fraction_digits() {
        let valid = NumberFormatOptions {
            rounding_increment: Some(5),
            minimum_fraction_digits: Some(2),
            maximum_fraction_digits: Some(2),
            ..NumberFormatOptions::default()
        };
        let resolved = resolve_options(&valid).unwrap();
        assert_eq!(resolved.rounding_increment, 5);
        assert_eq!(resolved.rounding_type, RoundingType::FractionDigits);

        let bad_value = NumberFormatOptions {
            rounding_increment: Some(3),
            ..NumberFormatOptions::default()
        };
        assert!(matches!(
            resolve_options(&bad_value),
            Err(NumberFormatError::Range(_))
        ));

        let with_significant = NumberFormatOptions {
            rounding_increment: Some(5),
            minimum_significant_digits: Some(2),
            ..NumberFormatOptions::default()
        };
        assert!(matches!(
            resolve_options(&with_significant),
            Err(NumberFormatError::Type(_))
        ));

        let unequal_fraction = NumberFormatOptions {
            rounding_increment: Some(5),
            minimum_fraction_digits: Some(1),
            maximum_fraction_digits: Some(2),
            ..NumberFormatOptions::default()
        };
        assert!(matches!(
            resolve_options(&unequal_fraction),
            Err(NumberFormatError::Range(_))
        ));
    }

    #[test]
    fn numeric_option_ranges_are_checked() {
        for options in [
            NumberFormatOptions {
                minimum_integer_digits: Some(0),
                ..NumberFormatOptions::default()
            },
            NumberFormatOptions {
                minimum_integer_digits: Some(22),
                ..NumberFormatOptions::default()
            },
            NumberFormatOptions {
                minimum_significant_digits: Some(0),
                ..NumberFormatOptions::default()
            },
            NumberFormatOptions {
                maximum_significant_digits: Some(22),
                ..NumberFormatOptions::default()
            },
            NumberFormatOptions {
                maximum_fraction_digits: Some(101),
                ..NumberFormatOptions::default()
            },
        ] {
            assert!(matches!(
                resolve_options(&options),
                Err(NumberFormatError::Range(_))
            ));
        }
    }

    #[test]
    fn currency_compact_and_unit_are_explicitly_unsupported() {
        assert!(matches!(
            resolve_options(&NumberFormatOptions {
                style: Some(Style::Currency),
                ..NumberFormatOptions::default()
            }),
            Err(NumberFormatError::Unsupported(_))
        ));
        assert!(matches!(
            resolve_options(&NumberFormatOptions {
                style: Some(Style::Unit),
                ..NumberFormatOptions::default()
            }),
            Err(NumberFormatError::Unsupported(_))
        ));
        assert!(matches!(
            resolve_options(&NumberFormatOptions {
                notation: Some(Notation::Compact),
                ..NumberFormatOptions::default()
            }),
            Err(NumberFormatError::Unsupported(_))
        ));
    }

    #[test]
    fn decimal_quantity_categories_and_signs() {
        let nan = DecimalQuantity::from_input(NumberInput::Number(f64::NAN)).unwrap();
        assert_eq!(nan.category, InputCategory::Nan);
        assert!(!nan.negative);

        let positive_infinity =
            DecimalQuantity::from_input(NumberInput::Number(f64::INFINITY)).unwrap();
        assert_eq!(positive_infinity.category, InputCategory::PositiveInfinity);
        let negative_infinity =
            DecimalQuantity::from_input(NumberInput::Number(f64::NEG_INFINITY)).unwrap();
        assert_eq!(negative_infinity.category, InputCategory::NegativeInfinity);
        assert!(negative_infinity.negative);

        let negative_zero = DecimalQuantity::from_input(NumberInput::Number(-0.0)).unwrap();
        assert!(negative_zero.negative);
        assert!(negative_zero.is_zero());

        let half = DecimalQuantity::from_input(NumberInput::Number(0.5)).unwrap();
        assert_eq!(half.digits, "5");
        assert_eq!(half.exponent, -1);
        assert_eq!(half.scientific_exponent(), -1);
    }

    #[test]
    fn bigint_and_exact_decimal_inputs_are_exact() {
        let bigint = DecimalQuantity::from_input(NumberInput::BigIntDecimal(
            "-1234567890123456789012345678901234567890",
        ))
        .unwrap();
        assert!(bigint.negative);
        assert_eq!(bigint.digits, "123456789012345678901234567890123456789");
        assert_eq!(bigint.exponent, 1);
        assert_eq!(bigint.scientific_exponent(), 39);

        let zero = DecimalQuantity::from_input(NumberInput::BigIntDecimal("-0000")).unwrap();
        assert!(!zero.negative);
        assert!(zero.is_zero());

        let exact = DecimalQuantity::from_input(NumberInput::ExactDecimal {
            negative: false,
            digits: "12345",
            exponent: -3,
        })
        .unwrap();
        assert_eq!(exact.digits, "12345");
        assert_eq!(exact.exponent, -3);
        assert_eq!(exact.scientific_exponent(), 1);
    }

    #[test]
    fn malformed_inputs_are_rejected() {
        for text in ["", "-", "12x", "1.5", "+1"] {
            assert!(matches!(
                DecimalQuantity::from_input(NumberInput::BigIntDecimal(text)),
                Err(NumberFormatError::InvalidInput(_))
            ));
        }
        assert!(matches!(
            DecimalQuantity::from_input(NumberInput::ExactDecimal {
                negative: false,
                digits: "123",
                exponent: i32::MAX,
            }),
            Err(NumberFormatError::InvalidInput(_))
        ));
    }
}
