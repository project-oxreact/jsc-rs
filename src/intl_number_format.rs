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
//! and the differential corpus. Currency, unit and compact affixes need
//! explicit data. The VM supplies generated patterns separately so it can
//! choose plural forms from the rounded coefficient.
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
    pub approximately_sign: String,
    pub range_separator: String,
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
            approximately_sign: String::from("~"),
            range_separator: String::from("\u{2013}"),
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

/// Currency display selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrencyDisplay {
    Code,
    Symbol,
    FormalSymbol,
    NarrowSymbol,
    Name,
    Never,
}

/// Currency sign selection. Accounting replaces a negative sign with
/// parentheses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrencySign {
    Standard,
    Accounting,
}

/// Whether the currency text precedes or follows the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrencyPosition {
    Prefix,
    Suffix,
}

/// Explicitly supplied currency data. No currency data is built in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrencyData {
    pub code: String,
    pub symbol: String,
    pub formal_symbol: String,
    pub narrow_symbol: String,
    pub name: String,
    pub digits: u8,
    pub position: CurrencyPosition,
    /// Explicit accounting-negative wrappers, for example `(` and `)`.
    pub accounting_prefix: String,
    pub accounting_suffix: String,
}

/// Unit display selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitDisplay {
    Short,
    Narrow,
    Long,
}

/// Whether the unit text precedes or follows the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitPosition {
    Prefix,
    Suffix,
}

/// Explicitly supplied unit data. Display strings are used verbatim; this core
/// does not select plural unit forms or CLDR unit names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitData {
    pub numerator: String,
    pub denominator: Option<String>,
    pub short: String,
    pub narrow: String,
    pub long: String,
    pub position: UnitPosition,
}

/// Compact display selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactDisplay {
    Short,
    Long,
}

/// One explicitly supplied compact-notation record.
///
/// `exponent` must be a non-negative multiple of three. `short` and `long` are
/// appended verbatim after the coefficient; this core does not synthesize a
/// locale pattern or a compact name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactRecord {
    pub exponent: i32,
    pub short: String,
    pub long: String,
}

/// Explicitly supplied compact-notation records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompactData {
    pub records: Vec<CompactRecord>,
}

/// Largest number of compact records accepted.
pub const MAX_COMPACT_RECORDS: usize = 64;

impl CompactData {
    /// Validates record count, exponents and suffixes.
    pub fn validate(&self) -> Result<(), NumberFormatError> {
        if self.records.len() > MAX_COMPACT_RECORDS {
            return Err(NumberFormatError::InvalidInput(
                "too many compact notation records",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for record in &self.records {
            if record.exponent < 0 || record.exponent > MAX_ABS_EXPONENT || record.exponent % 3 != 0
            {
                return Err(NumberFormatError::InvalidInput(
                    "compact exponent must be a non-negative multiple of three",
                ));
            }
            if !seen.insert(record.exponent) {
                return Err(NumberFormatError::InvalidInput(
                    "duplicate compact exponent",
                ));
            }
            for text in [&record.short, &record.long] {
                if text.is_empty() || text.len() > MAX_DATA_STRING_LEN {
                    return Err(NumberFormatError::InvalidInput(
                        "compact suffix is empty or too long",
                    ));
                }
            }
        }
        Ok(())
    }

    fn suffix(&self, exponent: i32, display: CompactDisplay) -> Option<&str> {
        self.records
            .iter()
            .find(|record| record.exponent == exponent)
            .map(|record| match display {
                CompactDisplay::Short => record.short.as_str(),
                CompactDisplay::Long => record.long.as_str(),
            })
    }

    fn exponent_for_magnitude(&self, magnitude: i32) -> i32 {
        self.records
            .iter()
            .map(|record| record.exponent)
            .filter(|exponent| *exponent <= magnitude)
            .max()
            .unwrap_or(0)
    }
}

/// Explicitly supplied locale data. Every record is caller-owned; nothing is
/// inferred from a locale tag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NumberFormatData {
    pub currency: Option<CurrencyData>,
    pub unit: Option<UnitData>,
    pub compact: Option<CompactData>,
}

/// Longest symbol or data string accepted from explicit records.
pub const MAX_DATA_STRING_LEN: usize = 256;

fn valid_identifier(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn valid_simple_unit(text: &str) -> bool {
    let mut parts = text.split('-');
    let Some(kind) = parts.next() else {
        return false;
    };
    let Some(subtype) = parts.next() else {
        return false;
    };
    parts.next().is_none()
        && !kind.is_empty()
        && !subtype.is_empty()
        && kind.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && subtype.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn valid_unit_option(text: &str) -> bool {
    match text.split_once("-per-") {
        Some((numerator, denominator)) => {
            valid_simple_unit(numerator) && valid_simple_unit(denominator)
        }
        None => valid_simple_unit(text),
    }
}

fn unit_identifier(unit: &UnitData) -> String {
    match &unit.denominator {
        Some(denominator) => format!("{}-per-{}", unit.numerator, denominator),
        None => unit.numerator.clone(),
    }
}

impl CurrencyData {
    /// Validates the explicit currency record.
    pub fn validate(&self) -> Result<(), NumberFormatError> {
        if self.code.len() != 3 || !self.code.bytes().all(|byte| byte.is_ascii_uppercase()) {
            return Err(NumberFormatError::InvalidInput(
                "currency code must be three uppercase ASCII letters",
            ));
        }
        if self.digits > 100 {
            return Err(NumberFormatError::InvalidInput(
                "currency digits is out of range",
            ));
        }
        for text in [
            &self.symbol,
            &self.formal_symbol,
            &self.narrow_symbol,
            &self.name,
            &self.accounting_prefix,
            &self.accounting_suffix,
        ] {
            if text.is_empty() || text.len() > MAX_DATA_STRING_LEN {
                return Err(NumberFormatError::InvalidInput(
                    "currency display string is empty or too long",
                ));
            }
        }
        Ok(())
    }
}

impl UnitData {
    /// Validates the explicit unit record. Identifiers are checked for shape,
    /// not against any CLDR sanctioned-unit list.
    pub fn validate(&self) -> Result<(), NumberFormatError> {
        if !valid_identifier(&self.numerator) {
            return Err(NumberFormatError::InvalidInput(
                "unit numerator is not a well-formed identifier",
            ));
        }
        if let Some(denominator) = &self.denominator
            && !valid_identifier(denominator)
        {
            return Err(NumberFormatError::InvalidInput(
                "unit denominator is not a well-formed identifier",
            ));
        }
        for text in [&self.short, &self.narrow, &self.long] {
            if text.is_empty() || text.len() > MAX_DATA_STRING_LEN {
                return Err(NumberFormatError::InvalidInput(
                    "unit display string is empty or too long",
                ));
            }
        }
        Ok(())
    }
}

impl NumberFormatData {
    /// Validates every supplied explicit record.
    pub fn validate(&self) -> Result<(), NumberFormatError> {
        if let Some(currency) = &self.currency {
            currency.validate()?;
        }
        if let Some(unit) = &self.unit {
            unit.validate()?;
        }
        if let Some(compact) = &self.compact {
            compact.validate()?;
        }
        Ok(())
    }
}

impl NumberSymbols {
    /// Validates that the explicitly supplied symbols are usable and bounded.
    pub fn validate(&self) -> Result<(), NumberFormatError> {
        for text in [
            &self.decimal,
            &self.group,
            &self.minus_sign,
            &self.plus_sign,
            &self.percent_sign,
            &self.nan,
            &self.infinity,
            &self.exponent_separator,
            &self.exponent_minus_sign,
            &self.approximately_sign,
            &self.range_separator,
        ] {
            if text.len() > MAX_DATA_STRING_LEN {
                return Err(NumberFormatError::InvalidInput("symbol is too long"));
            }
        }
        for text in [&self.decimal, &self.minus_sign, &self.nan, &self.infinity] {
            if text.is_empty() {
                return Err(NumberFormatError::InvalidInput("required symbol is empty"));
            }
        }
        for digit in &self.digits {
            if digit.is_empty() || digit.len() > MAX_DATA_STRING_LEN {
                return Err(NumberFormatError::InvalidInput("digit symbol is invalid"));
            }
        }
        Ok(())
    }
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
    pub currency_display: Option<CurrencyDisplay>,
    pub currency_sign: Option<CurrencySign>,
    pub unit_display: Option<UnitDisplay>,
    pub compact_display: Option<CompactDisplay>,
    pub currency: Option<String>,
    pub unit: Option<String>,
}

/// Option names in the order the ECMA-402 NumberFormat constructor reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OptionKey {
    Style,
    Currency,
    CurrencyDisplay,
    CurrencySign,
    Unit,
    UnitDisplay,
    Notation,
    MinimumIntegerDigits,
    MinimumFractionDigits,
    MaximumFractionDigits,
    MinimumSignificantDigits,
    MaximumSignificantDigits,
    RoundingIncrement,
    RoundingMode,
    RoundingPriority,
    TrailingZeroDisplay,
    CompactDisplay,
    UseGrouping,
    SignDisplay,
}

// The VM reads these properties in order before handing the converted values
// to OptionSource. The locale options precede this sequence.
pub(crate) const NUMBER_OPTIONS: &[(OptionKey, &str)] = {
    use OptionKey::*;
    &[
        (Style, "style"),
        (Currency, "currency"),
        (CurrencyDisplay, "currencyDisplay"),
        (CurrencySign, "currencySign"),
        (Unit, "unit"),
        (UnitDisplay, "unitDisplay"),
        (Notation, "notation"),
        (MinimumIntegerDigits, "minimumIntegerDigits"),
        (MinimumFractionDigits, "minimumFractionDigits"),
        (MaximumFractionDigits, "maximumFractionDigits"),
        (MinimumSignificantDigits, "minimumSignificantDigits"),
        (MaximumSignificantDigits, "maximumSignificantDigits"),
        (RoundingIncrement, "roundingIncrement"),
        (RoundingMode, "roundingMode"),
        (RoundingPriority, "roundingPriority"),
        (TrailingZeroDisplay, "trailingZeroDisplay"),
        (CompactDisplay, "compactDisplay"),
        (UseGrouping, "useGrouping"),
        (SignDisplay, "signDisplay"),
    ]
};

/// A raw option value supplied by a callback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionValue {
    String(String),
    Integer(i64),
    Boolean(bool),
}

/// Fallible option access. The formatter requests keys in constructor order;
/// an error stops the remaining reads.
pub trait OptionSource {
    fn get(&mut self, key: OptionKey) -> Result<Option<OptionValue>, NumberFormatError>;
}

fn wrong_type(key: &'static str) -> NumberFormatError {
    NumberFormatError::Type(key)
}

fn option_string(
    value: Option<OptionValue>,
    key: &'static str,
) -> Result<Option<String>, NumberFormatError> {
    match value {
        None => Ok(None),
        Some(OptionValue::String(text)) => Ok(Some(text)),
        Some(_) => Err(wrong_type(key)),
    }
}

fn option_integer(
    value: Option<OptionValue>,
    key: &'static str,
) -> Result<Option<i64>, NumberFormatError> {
    match value {
        None => Ok(None),
        Some(OptionValue::Integer(number)) => Ok(Some(number)),
        Some(_) => Err(wrong_type(key)),
    }
}

fn option_enum<T: Copy>(
    value: Option<OptionValue>,
    key: &'static str,
    choices: &[(&str, T)],
) -> Result<Option<T>, NumberFormatError> {
    match option_string(value, key)? {
        None => Ok(None),
        Some(text) => choices
            .iter()
            .find(|(name, _)| *name == text)
            .map(|(_, value)| Some(*value))
            .ok_or(NumberFormatError::Range(key)),
    }
}

fn option_boolean_or_grouping(
    value: Option<OptionValue>,
    key: &'static str,
) -> Result<Option<UseGrouping>, NumberFormatError> {
    match value {
        None => Ok(None),
        Some(OptionValue::Boolean(true)) => Ok(Some(UseGrouping::Always)),
        Some(OptionValue::Boolean(false)) => Ok(Some(UseGrouping::False)),
        Some(OptionValue::String(text)) => match text.as_str() {
            "min2" => Ok(Some(UseGrouping::Min2)),
            "auto" => Ok(Some(UseGrouping::Auto)),
            "always" => Ok(Some(UseGrouping::Always)),
            _ => Err(NumberFormatError::Range(key)),
        },
        Some(_) => Err(wrong_type(key)),
    }
}

fn digit_option(
    value: Option<i64>,
    minimum: i64,
    maximum: i64,
    key: &'static str,
) -> Result<Option<u8>, NumberFormatError> {
    match value {
        None => Ok(None),
        Some(number) if (minimum..=maximum).contains(&number) => Ok(Some(number as u8)),
        Some(_) => Err(NumberFormatError::Range(key)),
    }
}

impl NumberFormatOptions {
    /// Reads options from a fallible source in ECMA-402 constructor order.
    ///
    /// `minimumIntegerDigits` and `roundingIncrement` are range-checked as they
    /// are read, matching the pinned implementation. The four fraction and
    /// significant values are collected first and range-checked after every
    /// option has been requested, so a callback observes the full read order
    /// before a digit-range error is reported.
    pub fn from_source<S: OptionSource>(source: &mut S) -> Result<Self, NumberFormatError> {
        let style = option_enum(
            source.get(OptionKey::Style)?,
            "style must be \"decimal\", \"percent\", \"currency\", or \"unit\"",
            &[
                ("decimal", Style::Decimal),
                ("percent", Style::Percent),
                ("currency", Style::Currency),
                ("unit", Style::Unit),
            ],
        )?
        .unwrap_or(Style::Decimal);

        let currency = if style == Style::Currency {
            option_string(
                source.get(OptionKey::Currency)?,
                "currency must be a string",
            )?
        } else {
            None
        };
        let currency_display = option_enum(
            source.get(OptionKey::CurrencyDisplay)?,
            "currencyDisplay is invalid",
            &[
                ("code", CurrencyDisplay::Code),
                ("symbol", CurrencyDisplay::Symbol),
                ("formalSymbol", CurrencyDisplay::FormalSymbol),
                ("narrowSymbol", CurrencyDisplay::NarrowSymbol),
                ("name", CurrencyDisplay::Name),
                ("never", CurrencyDisplay::Never),
            ],
        )?;
        let currency_sign = option_enum(
            source.get(OptionKey::CurrencySign)?,
            "currencySign is invalid",
            &[
                ("standard", CurrencySign::Standard),
                ("accounting", CurrencySign::Accounting),
            ],
        )?;
        let unit = option_string(source.get(OptionKey::Unit)?, "unit must be a string")?;
        let unit_display = option_enum(
            source.get(OptionKey::UnitDisplay)?,
            "unitDisplay is invalid",
            &[
                ("short", UnitDisplay::Short),
                ("narrow", UnitDisplay::Narrow),
                ("long", UnitDisplay::Long),
            ],
        )?;
        let notation = option_enum(
            source.get(OptionKey::Notation)?,
            "notation is invalid",
            &[
                ("standard", Notation::Standard),
                ("scientific", Notation::Scientific),
                ("engineering", Notation::Engineering),
                ("compact", Notation::Compact),
            ],
        )?;

        let minimum_integer_digits = match option_integer(
            source.get(OptionKey::MinimumIntegerDigits)?,
            "minimumIntegerDigits must be a number",
        )? {
            Some(number) if (1..=21).contains(&number) => Some(number as u8),
            Some(_) => {
                return Err(NumberFormatError::Range(
                    "minimumIntegerDigits is out of range",
                ));
            }
            None => None,
        };
        let raw_minimum_fraction = option_integer(
            source.get(OptionKey::MinimumFractionDigits)?,
            "minimumFractionDigits must be a number",
        )?;
        let raw_maximum_fraction = option_integer(
            source.get(OptionKey::MaximumFractionDigits)?,
            "maximumFractionDigits must be a number",
        )?;
        let raw_minimum_significant = option_integer(
            source.get(OptionKey::MinimumSignificantDigits)?,
            "minimumSignificantDigits must be a number",
        )?;
        let raw_maximum_significant = option_integer(
            source.get(OptionKey::MaximumSignificantDigits)?,
            "maximumSignificantDigits must be a number",
        )?;
        let rounding_increment = match option_integer(
            source.get(OptionKey::RoundingIncrement)?,
            "roundingIncrement must be a number",
        )? {
            Some(number)
                if (1..=5000).contains(&number)
                    && ROUNDING_INCREMENTS.contains(&(number as u32)) =>
            {
                Some(number as u32)
            }
            Some(_) => {
                return Err(NumberFormatError::Range(
                    "roundingIncrement is not an allowed value",
                ));
            }
            None => None,
        };
        let rounding_mode = option_enum(
            source.get(OptionKey::RoundingMode)?,
            "roundingMode is invalid",
            &[
                ("ceil", RoundingMode::Ceil),
                ("floor", RoundingMode::Floor),
                ("expand", RoundingMode::Expand),
                ("trunc", RoundingMode::Trunc),
                ("halfCeil", RoundingMode::HalfCeil),
                ("halfFloor", RoundingMode::HalfFloor),
                ("halfExpand", RoundingMode::HalfExpand),
                ("halfTrunc", RoundingMode::HalfTrunc),
                ("halfEven", RoundingMode::HalfEven),
            ],
        )?;
        let rounding_priority = option_enum(
            source.get(OptionKey::RoundingPriority)?,
            "roundingPriority is invalid",
            &[
                ("auto", RoundingPriority::Auto),
                ("morePrecision", RoundingPriority::MorePrecision),
                ("lessPrecision", RoundingPriority::LessPrecision),
            ],
        )?;
        let trailing_zero_display = option_enum(
            source.get(OptionKey::TrailingZeroDisplay)?,
            "trailingZeroDisplay is invalid",
            &[
                ("auto", TrailingZeroDisplay::Auto),
                ("stripIfInteger", TrailingZeroDisplay::StripIfInteger),
            ],
        )?;
        let compact_display = option_enum(
            source.get(OptionKey::CompactDisplay)?,
            "compactDisplay is invalid",
            &[
                ("short", CompactDisplay::Short),
                ("long", CompactDisplay::Long),
            ],
        )?;
        let use_grouping = option_boolean_or_grouping(
            source.get(OptionKey::UseGrouping)?,
            "useGrouping is invalid",
        )?;
        let sign_display = option_enum(
            source.get(OptionKey::SignDisplay)?,
            "signDisplay is invalid",
            &[
                ("auto", SignDisplay::Auto),
                ("never", SignDisplay::Never),
                ("always", SignDisplay::Always),
                ("exceptZero", SignDisplay::ExceptZero),
                ("negative", SignDisplay::Negative),
            ],
        )?;

        Ok(Self {
            style: Some(style),
            notation,
            minimum_integer_digits,
            minimum_fraction_digits: digit_option(
                raw_minimum_fraction,
                0,
                100,
                "minimumFractionDigits is out of range",
            )?,
            maximum_fraction_digits: digit_option(
                raw_maximum_fraction,
                0,
                100,
                "maximumFractionDigits is out of range",
            )?,
            minimum_significant_digits: digit_option(
                raw_minimum_significant,
                1,
                21,
                "minimumSignificantDigits is out of range",
            )?,
            maximum_significant_digits: digit_option(
                raw_maximum_significant,
                1,
                21,
                "maximumSignificantDigits is out of range",
            )?,
            rounding_increment,
            rounding_mode,
            rounding_priority,
            trailing_zero_display,
            sign_display,
            use_grouping,
            currency_display,
            currency_sign,
            unit_display,
            compact_display,
            currency,
            unit,
        })
    }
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
    pub currency_display: CurrencyDisplay,
    pub currency_sign: CurrencySign,
    pub unit_display: UnitDisplay,
    pub compact_display: CompactDisplay,
    pub currency: Option<String>,
    pub unit: Option<String>,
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
    data: NumberFormatData,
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
        Self::with_data(options, symbols, NumberFormatData::default())
    }

    /// Validates options, symbols and explicit locale data.
    pub fn with_data(
        options: NumberFormatOptions,
        symbols: NumberSymbols,
        data: NumberFormatData,
    ) -> Result<Self, NumberFormatError> {
        symbols.validate()?;
        data.validate()?;
        Ok(Self {
            resolved: resolve_options_with_data(&options, Some(&data))?,
            symbols,
            data,
        })
    }

    /// Reads options in ECMA-402 constructor order from a fallible source,
    /// then validates them with the supplied explicit data.
    pub fn from_source<S: OptionSource>(
        source: &mut S,
        symbols: NumberSymbols,
        data: NumberFormatData,
    ) -> Result<Self, NumberFormatError> {
        let options = NumberFormatOptions::from_source(source)?;
        Self::with_data(options, symbols, data)
    }

    pub fn resolved(&self) -> &ResolvedNumberFormat {
        &self.resolved
    }

    pub fn symbols(&self) -> &NumberSymbols {
        &self.symbols
    }

    pub fn data(&self) -> &NumberFormatData {
        &self.data
    }
}

/// Applies the ECMA-402 digit-option defaults and validation rules without
/// locale data. Currency, unit and compact styles are therefore unsupported.
pub fn resolve_options(
    options: &NumberFormatOptions,
) -> Result<ResolvedNumberFormat, NumberFormatError> {
    resolve_options_with_data(options, None)
}

/// Applies the digit-option rules with optional explicit locale data.
pub fn resolve_options_with_data(
    options: &NumberFormatOptions,
    data: Option<&NumberFormatData>,
) -> Result<ResolvedNumberFormat, NumberFormatError> {
    if let Some(data) = data {
        data.validate()?;
    }
    let style = options.style.unwrap_or(Style::Decimal);
    let notation = options.notation.unwrap_or(Notation::Standard);
    let currency = data.and_then(|data| data.currency.as_ref());
    let unit = data.and_then(|data| data.unit.as_ref());
    if style == Style::Currency && currency.is_none() {
        return Err(NumberFormatError::Unsupported(
            "currency style requires explicit currency data",
        ));
    }
    if style == Style::Unit && unit.is_none() {
        return Err(NumberFormatError::Unsupported(
            "unit style requires explicit unit data",
        ));
    }
    let compact = data.and_then(|data| data.compact.as_ref());
    if notation == Notation::Compact && compact.is_none() {
        return Err(NumberFormatError::Unsupported(
            "compact notation requires explicit compact data",
        ));
    }

    let resolved_currency = if style == Style::Currency {
        let currency = currency.expect("currency style was checked above");
        match &options.currency {
            Some(text) => {
                let code = text.to_ascii_uppercase();
                if code.len() != 3 || !code.bytes().all(|byte| byte.is_ascii_uppercase()) {
                    return Err(NumberFormatError::Range(
                        "currency must be a three-letter ASCII code",
                    ));
                }
                if code != currency.code {
                    return Err(NumberFormatError::Unsupported(
                        "currency data for the requested code is not supplied",
                    ));
                }
                Some(code)
            }
            None => Some(currency.code.clone()),
        }
    } else {
        None
    };

    if let Some(text) = &options.unit
        && !valid_unit_option(text)
    {
        return Err(NumberFormatError::Range(
            "unit is not a well-formed unit identifier",
        ));
    }
    let resolved_unit = if style == Style::Unit {
        let unit = unit.expect("unit style was checked above");
        let identifier = unit_identifier(unit);
        if let Some(text) = &options.unit
            && text != &identifier
        {
            return Err(NumberFormatError::Unsupported(
                "unit data for the requested identifier is not supplied",
            ));
        }
        Some(identifier)
    } else {
        None
    };

    resolve_digits(
        options,
        currency.map_or(2, |c| c.digits),
        resolved_currency,
        resolved_unit,
    )
}

/// Digit resolution shared by explicit records and the script locale provider.
/// Callers validate and canonicalize currency and unit identifiers first.
pub(crate) fn resolve_digits(
    options: &NumberFormatOptions,
    currency_digits: u8,
    resolved_currency: Option<String>,
    resolved_unit: Option<String>,
) -> Result<ResolvedNumberFormat, NumberFormatError> {
    let style = options.style.unwrap_or(Style::Decimal);
    let notation = options.notation.unwrap_or(Notation::Standard);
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
    let use_grouping = options
        .use_grouping
        .unwrap_or(if notation == Notation::Compact {
            UseGrouping::Min2
        } else {
            UseGrouping::Auto
        });

    let (minimum_fraction_digits_default, mut maximum_fraction_digits_default) =
        if style == Style::Currency && notation == Notation::Standard {
            let digits = currency_digits;
            if digits > 100 {
                return Err(NumberFormatError::InvalidInput(
                    "currency digits is out of range",
                ));
            }
            (digits, digits)
        } else {
            (0, if style == Style::Percent { 0 } else { 3 })
        };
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
            if let Some(value) = raw_minimum
                && value > 100
            {
                return Err(NumberFormatError::Range(
                    "minimumFractionDigits is out of range",
                ));
            }
            if let Some(value) = raw_maximum
                && value > 100
            {
                return Err(NumberFormatError::Range(
                    "maximumFractionDigits is out of range",
                ));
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
        currency_display: options.currency_display.unwrap_or(CurrencyDisplay::Symbol),
        currency_sign: options.currency_sign.unwrap_or(CurrencySign::Standard),
        unit_display: options.unit_display.unwrap_or(UnitDisplay::Short),
        compact_display: options.compact_display.unwrap_or(CompactDisplay::Short),
        currency: resolved_currency,
        unit: resolved_unit,
    })
}

/// A structured number part, matching ECMA-402 part types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartType {
    Integer,
    Group,
    Decimal,
    Fraction,
    PlusSign,
    MinusSign,
    PercentSign,
    ExponentSeparator,
    ExponentMinusSign,
    ExponentInteger,
    ApproximatelySign,
    Literal,
    Currency,
    Unit,
    Compact,
    Nan,
    Infinity,
}

/// One entry of `formatToParts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: PartType,
    pub value: String,
}

/// Which endpoint a range part belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeSource {
    Shared,
    StartRange,
    EndRange,
}

/// One entry of `formatRangeToParts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangePart {
    pub part: Part,
    pub source: RangeSource,
}

/// Plural rule type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PluralType {
    Cardinal,
    Ordinal,
}

/// Plural categories from ECMA-402.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl PluralCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }
}

/// Decimal plural operands.
///
/// `n` is the absolute value of the formatted decimal coefficient, `i` the
/// integer digits, `v`/`w` the visible fraction digit counts with and without
/// trailing zeros, `f`/`t` the fraction digits as integers with and without
/// trailing zeros, and `c` the compact exponent. No locale rule data is
/// embedded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralOperands {
    pub n: String,
    pub i: String,
    pub v: u32,
    pub w: u32,
    pub f: String,
    pub t: String,
    pub c: i32,
    /// CLDR exponent operand; equal to `c` for compact notation.
    pub e: i32,
}

impl PluralOperands {
    /// Derives operands from a plain formatted decimal string and a compact
    /// exponent. Scientific notation is not a PluralRules notation, but callers
    /// may still pass the coefficient with `c` set as needed.
    pub fn from_decimal_string(
        text: &str,
        compact_exponent: i32,
    ) -> Result<Self, NumberFormatError> {
        if text.len() > MAX_INPUT_DIGITS + 1 {
            return Err(NumberFormatError::InvalidInput("plural input is too long"));
        }
        if compact_exponent.unsigned_abs() > MAX_ABS_EXPONENT as u32 {
            return Err(NumberFormatError::InvalidInput(
                "plural exponent is too large",
            ));
        }
        let text = text
            .strip_prefix('-')
            .or_else(|| text.strip_prefix('+'))
            .unwrap_or(text);
        let mut parts = text.split('.');
        let integer_part = parts.next().unwrap_or("");
        let fraction_part = parts.next().unwrap_or("");
        if parts.next().is_some()
            || (integer_part.is_empty() && fraction_part.is_empty())
            || !integer_part.bytes().all(|byte| byte.is_ascii_digit())
            || !fraction_part.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(NumberFormatError::InvalidInput(
                "plural input is not a decimal string",
            ));
        }
        let integer = normalize_digits(integer_part);
        let visible_fraction = fraction_part;
        let trimmed_fraction = visible_fraction.trim_end_matches('0');
        let fraction = normalize_digits(visible_fraction);
        let trimmed = normalize_digits(trimmed_fraction);
        let n = if trimmed_fraction.is_empty() {
            integer.clone()
        } else {
            format!("{}.{}", integer, trimmed_fraction)
        };
        Ok(Self {
            n,
            i: integer,
            v: visible_fraction.len() as u32,
            w: trimmed_fraction.len() as u32,
            f: fraction,
            t: trimmed,
            c: compact_exponent,
            e: compact_exponent,
        })
    }
}

/// One explicitly supplied plural-category record. This is test/consumer data,
/// not CLDR plural rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralRuleRecord {
    pub plural_type: PluralType,
    pub n: String,
    pub c: i32,
    pub category: PluralCategory,
}

/// Largest number of explicit plural records accepted.
pub const MAX_PLURAL_RECORDS: usize = 256;

/// An explicitly supplied plural-category fixture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralFixture {
    pub records: Vec<PluralRuleRecord>,
    pub default: PluralCategory,
}

impl PluralFixture {
    /// Validates record count, operand strings and duplicate keys.
    pub fn validate(&self) -> Result<(), NumberFormatError> {
        if self.records.len() > MAX_PLURAL_RECORDS {
            return Err(NumberFormatError::InvalidInput("too many plural records"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for record in &self.records {
            if record.n.is_empty()
                || record.n.len() > MAX_INPUT_DIGITS + 1
                || !record
                    .n
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'.')
            {
                return Err(NumberFormatError::InvalidInput(
                    "plural record operand is invalid",
                ));
            }
            if record.c.unsigned_abs() > MAX_ABS_EXPONENT as u32 {
                return Err(NumberFormatError::InvalidInput(
                    "plural record exponent is too large",
                ));
            }
            if !seen.insert((record.plural_type, record.n.clone(), record.c)) {
                return Err(NumberFormatError::InvalidInput("duplicate plural record"));
            }
        }
        Ok(())
    }

    /// Selects the explicit category for the operands, or the fixture default.
    pub fn select(&self, plural_type: PluralType, operands: &PluralOperands) -> PluralCategory {
        self.records
            .iter()
            .find(|record| {
                record.plural_type == plural_type
                    && record.n == operands.n
                    && record.c == operands.c
            })
            .map(|record| record.category)
            .unwrap_or(self.default)
    }
}

/// The result of resolving a plural category for one value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralResult {
    pub category: PluralCategory,
    pub formatted: String,
    pub operands: Option<PluralOperands>,
}

/// One explicitly supplied plural-range mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralRangeRecord {
    pub plural_type: PluralType,
    pub start: PluralCategory,
    pub end: PluralCategory,
    pub category: PluralCategory,
}

/// Largest number of explicit plural-range records accepted.
pub const MAX_PLURAL_RANGE_RECORDS: usize = 256;

/// A complete, explicitly supplied plural rule set for cardinal, ordinal and
/// range selection. No CLDR rule tables are embedded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralRules {
    pub cardinal: PluralFixture,
    pub ordinal: PluralFixture,
    pub ranges: Vec<PluralRangeRecord>,
    pub range_default: PluralCategory,
}

impl PluralRules {
    /// Validates both fixtures and the range records.
    pub fn validate(&self) -> Result<(), NumberFormatError> {
        self.cardinal.validate()?;
        self.ordinal.validate()?;
        if self.ranges.len() > MAX_PLURAL_RANGE_RECORDS {
            return Err(NumberFormatError::InvalidInput(
                "too many plural range records",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for record in &self.ranges {
            if !seen.insert((record.plural_type, record.start, record.end)) {
                return Err(NumberFormatError::InvalidInput(
                    "duplicate plural range record",
                ));
            }
        }
        Ok(())
    }

    pub fn fixture(&self, plural_type: PluralType) -> &PluralFixture {
        match plural_type {
            PluralType::Cardinal => &self.cardinal,
            PluralType::Ordinal => &self.ordinal,
        }
    }

    /// Selects a single-value category from the matching fixture.
    pub fn select(&self, plural_type: PluralType, operands: &PluralOperands) -> PluralCategory {
        self.fixture(plural_type).select(plural_type, operands)
    }

    /// Selects a range category from explicit records, or the range default.
    pub fn select_range(
        &self,
        plural_type: PluralType,
        start: PluralCategory,
        end: PluralCategory,
    ) -> PluralCategory {
        self.ranges
            .iter()
            .find(|record| {
                record.plural_type == plural_type && record.start == start && record.end == end
            })
            .map(|record| record.category)
            .unwrap_or(self.range_default)
    }
}

/// The result of resolving a plural range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralRangeResult {
    pub category: PluralCategory,
    pub start: PluralResult,
    pub end: PluralResult,
}

/// The unsigned rounding modes from ECMA-402 Table 31.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnsignedRoundingMode {
    Zero,
    Infinity,
    HalfZero,
    HalfInfinity,
    HalfEven,
}

fn unsigned_rounding_mode(mode: RoundingMode, negative: bool) -> UnsignedRoundingMode {
    match (mode, negative) {
        (RoundingMode::Ceil, false) | (RoundingMode::Floor, true) => UnsignedRoundingMode::Infinity,
        (RoundingMode::Ceil, true) | (RoundingMode::Floor, false) => UnsignedRoundingMode::Zero,
        (RoundingMode::Expand, _) => UnsignedRoundingMode::Infinity,
        (RoundingMode::Trunc, _) => UnsignedRoundingMode::Zero,
        (RoundingMode::HalfCeil, false) | (RoundingMode::HalfFloor, true) => {
            UnsignedRoundingMode::HalfInfinity
        }
        (RoundingMode::HalfCeil, true) | (RoundingMode::HalfFloor, false) => {
            UnsignedRoundingMode::HalfZero
        }
        (RoundingMode::HalfExpand, _) => UnsignedRoundingMode::HalfInfinity,
        (RoundingMode::HalfTrunc, _) => UnsignedRoundingMode::HalfZero,
        (RoundingMode::HalfEven, _) => UnsignedRoundingMode::HalfEven,
    }
}

/// Chooses the upper bracket when `compare` is the sign of `2x - (r1 + r2)`.
fn choose_upper(compare: std::cmp::Ordering, mode: UnsignedRoundingMode, tie_upper: bool) -> bool {
    use std::cmp::Ordering;
    match mode {
        UnsignedRoundingMode::Zero => false,
        UnsignedRoundingMode::Infinity => true,
        UnsignedRoundingMode::HalfZero => compare == Ordering::Greater,
        UnsignedRoundingMode::HalfInfinity => compare != Ordering::Less,
        UnsignedRoundingMode::HalfEven => match compare {
            Ordering::Less => false,
            Ordering::Greater => true,
            Ordering::Equal => tie_upper,
        },
    }
}

/// The result of `ToRawPrecision` or `ToRawFixed`.
struct RawNumber {
    formatted: String,
    integer_digits_count: usize,
    rounding_magnitude: i32,
    scientific_exponent: Option<i32>,
    zero: bool,
}

fn zeros(count: usize) -> String {
    "0".repeat(count)
}

fn normalize_digits(digits: &str) -> String {
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        String::from("0")
    } else {
        String::from(trimmed)
    }
}

fn all_zero(digits: &str) -> bool {
    digits.bytes().all(|byte| byte == b'0')
}

fn compare_unsigned(left: &str, right: &str) -> std::cmp::Ordering {
    let left = normalize_digits(left);
    let right = normalize_digits(right);
    left.len()
        .cmp(&right.len())
        .then_with(|| left.as_bytes().cmp(right.as_bytes()))
}

fn div_rem_small(digits: &str, divisor: u32) -> (String, u32) {
    let divisor = u64::from(divisor);
    let mut quotient = Vec::with_capacity(digits.len());
    let mut remainder = 0_u64;
    for byte in digits.bytes() {
        let current = remainder * 10 + u64::from(byte - b'0');
        quotient.push(b'0' + (current / divisor) as u8);
        remainder = current % divisor;
    }
    (
        normalize_digits(std::str::from_utf8(&quotient).expect("decimal digits")),
        remainder as u32,
    )
}

fn add_small(digits: &str, addend: u32) -> String {
    let mut bytes = digits.as_bytes().to_vec();
    let mut carry = u64::from(addend);
    let mut index = bytes.len();
    while index > 0 && carry != 0 {
        index -= 1;
        let value = u64::from(bytes[index] - b'0') + carry;
        bytes[index] = b'0' + (value % 10) as u8;
        carry = value / 10;
    }
    while carry != 0 {
        bytes.insert(0, b'0' + (carry % 10) as u8);
        carry /= 10;
    }
    normalize_digits(std::str::from_utf8(&bytes).expect("decimal digits"))
}

fn sub_small(digits: &str, subtrahend: u32) -> String {
    let mut bytes = digits.as_bytes().to_vec();
    let mut borrow = i64::from(subtrahend);
    let mut index = bytes.len();
    while index > 0 && borrow != 0 {
        index -= 1;
        // Carry the unconsumed decimal digits as well as a possible
        // borrow from this position. Increments can be as large as 5000.
        let value = i64::from(bytes[index] - b'0') - borrow % 10;
        borrow = borrow / 10 + i64::from(value < 0);
        let value = value.rem_euclid(10);
        bytes[index] = b'0' + value as u8;
    }
    normalize_digits(std::str::from_utf8(&bytes).expect("decimal digits"))
}

fn double_unsigned(digits: &str) -> String {
    let mut bytes = digits.as_bytes().to_vec();
    let mut carry = 0_u8;
    let mut index = bytes.len();
    while index > 0 {
        index -= 1;
        let value = (bytes[index] - b'0') * 2 + carry;
        bytes[index] = b'0' + value % 10;
        carry = value / 10;
    }
    if carry != 0 {
        bytes.insert(0, b'0' + carry);
    }
    normalize_digits(std::str::from_utf8(&bytes).expect("decimal digits"))
}

/// Splits the last `count` decimal places off `digits`.
fn split_low(digits: &str, count: usize) -> (String, String) {
    if count == 0 {
        return (String::from(digits), String::new());
    }
    if count >= digits.len() {
        return (
            String::from("0"),
            format!("{}{}", zeros(count - digits.len()), digits),
        );
    }
    let split = digits.len() - count;
    (
        String::from(&digits[..split]),
        String::from(&digits[split..]),
    )
}

fn strip_fraction_zeros(formatted: &mut String, mut cut: usize) {
    // ECMA-402 trims only when the formatted string contains a decimal point.
    if !formatted.contains('.') {
        return;
    }
    while cut > 0 && formatted.ends_with('0') {
        formatted.pop();
        cut -= 1;
    }
    if formatted.ends_with('.') {
        formatted.pop();
    }
}

/// ECMA-402 `ToRawFixed`.
fn raw_fixed(
    digits: &str,
    exponent: i32,
    minimum_fraction: usize,
    maximum_fraction: usize,
    rounding_increment: u32,
    mode: UnsignedRoundingMode,
) -> RawNumber {
    let fraction = maximum_fraction;
    let shift = i64::from(exponent) + fraction as i64;
    let (high, low, low_count) = if shift >= 0 {
        (
            normalize_digits(&format!("{}{}", digits, zeros(shift as usize))),
            String::new(),
            0,
        )
    } else {
        let count = (-shift) as usize;
        let (high, low) = split_low(digits, count);
        (high, low, count)
    };

    let (quotient, remainder) = div_rem_small(&high, rounding_increment);
    let rounded_down = if remainder == 0 {
        high.clone()
    } else {
        sub_small(&high, remainder)
    };
    let exactly_lower = remainder == 0 && all_zero(&low);
    let upper = if exactly_lower {
        false
    } else {
        let remainder_digits = if low_count == 0 {
            remainder.to_string()
        } else {
            format!("{}{}", remainder, low)
        };
        let left = double_unsigned(&remainder_digits);
        let right = if low_count == 0 {
            rounding_increment.to_string()
        } else {
            format!("{}{}", rounding_increment, zeros(low_count))
        };
        let tie_upper = quotient
            .bytes()
            .last()
            .is_some_and(|digit| (digit - b'0') % 2 == 1);
        choose_upper(compare_unsigned(&left, &right), mode, tie_upper)
    };

    let coefficient = if upper {
        add_small(&rounded_down, rounding_increment)
    } else {
        rounded_down
    };
    let zero = coefficient == "0";
    let mut formatted = if zero {
        String::from("0")
    } else {
        coefficient.clone()
    };
    let mut integer_digits_count = formatted.len();
    if fraction != 0 {
        let mut digits = formatted;
        if digits.len() <= fraction {
            digits = format!("{}{}", zeros(fraction + 1 - digits.len()), digits);
        }
        let split = digits.len() - fraction;
        integer_digits_count = split;
        formatted = format!("{}.{}", &digits[..split], &digits[split..]);
    }
    strip_fraction_zeros(&mut formatted, maximum_fraction - minimum_fraction);

    let scientific_exponent = if zero {
        None
    } else {
        Some(coefficient.len() as i32 - 1 - fraction as i32)
    };
    RawNumber {
        formatted,
        integer_digits_count,
        rounding_magnitude: -(fraction as i32),
        scientific_exponent,
        zero,
    }
}

fn compare_remainder_to_half(remainder: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let Some(&first) = remainder.as_bytes().first() else {
        return Ordering::Less;
    };
    match first {
        b'0'..=b'4' => Ordering::Less,
        b'5' => {
            if remainder.as_bytes()[1..].iter().any(|digit| *digit != b'0') {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        }
        _ => Ordering::Greater,
    }
}

/// ECMA-402 `ToRawPrecision` for zero.
fn raw_precision_zero(minimum: usize, maximum: usize) -> RawNumber {
    let precision = maximum;
    let mut formatted = if precision == 1 {
        String::from("0")
    } else {
        format!("0.{}", zeros(precision - 1))
    };
    strip_fraction_zeros(&mut formatted, maximum - minimum);
    RawNumber {
        formatted,
        integer_digits_count: 1,
        rounding_magnitude: 1 - precision as i32,
        scientific_exponent: None,
        zero: true,
    }
}

/// ECMA-402 `ToRawPrecision` for a positive non-zero value.
fn raw_precision(
    digits: &str,
    exponent: i32,
    minimum_precision: usize,
    maximum_precision: usize,
    mode: UnsignedRoundingMode,
) -> RawNumber {
    let precision = maximum_precision;
    let scientific = digits.len() as i32 + exponent - 1;

    let mut floor_coefficient = if digits.len() >= precision {
        String::from(&digits[..precision])
    } else {
        format!("{}{}", digits, zeros(precision - digits.len()))
    };
    let exactly_lower = digits.len() <= precision;
    let upper = if exactly_lower {
        false
    } else {
        let remainder = &digits[precision..];
        let tie_upper = floor_coefficient
            .bytes()
            .last()
            .is_some_and(|digit| (digit - b'0') % 2 == 1);
        choose_upper(compare_remainder_to_half(remainder), mode, tie_upper)
    };

    let mut scientific_exponent = scientific;
    let coefficient = if upper {
        let incremented = add_small(&floor_coefficient, 1);
        if incremented.len() > precision {
            floor_coefficient = format!("1{}", zeros(precision - 1));
            scientific_exponent += 1;
            floor_coefficient
        } else {
            incremented
        }
    } else {
        floor_coefficient
    };

    let mut formatted = if scientific_exponent >= precision as i32 - 1 {
        format!(
            "{}{}",
            coefficient,
            zeros((scientific_exponent - precision as i32 + 1) as usize)
        )
    } else if scientific_exponent >= 0 {
        let split = scientific_exponent as usize + 1;
        format!("{}.{}", &coefficient[..split], &coefficient[split..])
    } else {
        format!(
            "0.{}{}",
            zeros((-(scientific_exponent + 1)) as usize),
            coefficient
        )
    };
    let integer_digits_count = if scientific_exponent >= 0 {
        scientific_exponent as usize + 1
    } else {
        1
    };
    strip_fraction_zeros(&mut formatted, maximum_precision - minimum_precision);

    RawNumber {
        formatted,
        integer_digits_count,
        rounding_magnitude: scientific_exponent - precision as i32 + 1,
        scientific_exponent: Some(scientific_exponent),
        zero: false,
    }
}

/// The rounded text produced by `FormatNumericToString`.
struct FormattedNumeric {
    string: String,
    negative: bool,
    zero: bool,
    scientific_exponent: Option<i32>,
}

/// A formatted finite number plus the notation exponent that scales it.
struct NumericLayout {
    string: String,
    exponent: i32,
    category: SignCategory,
}

fn is_integer_text(text: &str) -> bool {
    match text.split_once('.') {
        Some((_, fraction)) => all_zero(fraction),
        None => true,
    }
}

fn format_numeric_to_string(
    quantity: &DecimalQuantity,
    resolved: &ResolvedNumberFormat,
) -> FormattedNumeric {
    let mode = unsigned_rounding_mode(resolved.rounding_mode, quantity.negative);
    let fraction = || {
        raw_fixed(
            &quantity.digits,
            quantity.exponent,
            resolved.minimum_fraction_digits as usize,
            resolved.maximum_fraction_digits as usize,
            resolved.rounding_increment,
            mode,
        )
    };
    let precision = || {
        if quantity.is_zero() {
            raw_precision_zero(
                resolved.minimum_significant_digits as usize,
                resolved.maximum_significant_digits as usize,
            )
        } else {
            raw_precision(
                &quantity.digits,
                quantity.exponent,
                resolved.minimum_significant_digits as usize,
                resolved.maximum_significant_digits as usize,
                mode,
            )
        }
    };

    let raw = match resolved.rounding_type {
        RoundingType::FractionDigits => fraction(),
        RoundingType::SignificantDigits => precision(),
        RoundingType::MorePrecision | RoundingType::LessPrecision => {
            let fraction_result = fraction();
            let precision_result = precision();
            let fixed_is_more_precise =
                fraction_result.rounding_magnitude < precision_result.rounding_magnitude;
            let choose_fraction = match resolved.rounding_type {
                RoundingType::MorePrecision => fixed_is_more_precise,
                RoundingType::LessPrecision => !fixed_is_more_precise,
                _ => unreachable!(),
            };
            if choose_fraction {
                fraction_result
            } else {
                precision_result
            }
        }
    };

    let mut string = raw.formatted;
    if resolved.trailing_zero_display == TrailingZeroDisplay::StripIfInteger
        && is_integer_text(&string)
        && let Some(index) = string.find('.')
    {
        string.truncate(index);
    }
    let minimum_integer = resolved.minimum_integer_digits as usize;
    if raw.integer_digits_count < minimum_integer {
        string = format!(
            "{}{}",
            zeros(minimum_integer - raw.integer_digits_count),
            string
        );
    }

    FormattedNumeric {
        string,
        negative: quantity.negative,
        zero: raw.zero,
        scientific_exponent: raw.scientific_exponent,
    }
}

/// ECMA-402 `ComputeExponentForMagnitude` for the supported notations.
fn exponent_for_magnitude(
    magnitude: i32,
    notation: Notation,
    compact: &impl Fn(i32) -> i32,
) -> i32 {
    match notation {
        Notation::Standard => 0,
        Notation::Scientific => magnitude,
        Notation::Engineering => magnitude.div_euclid(3) * 3,
        Notation::Compact => compact(magnitude),
    }
}

/// ECMA-402 `ComputeExponent`, including the carry to the next magnitude.
fn compute_exponent(
    quantity: &DecimalQuantity,
    resolved: &ResolvedNumberFormat,
    compact: &impl Fn(i32) -> i32,
) -> i32 {
    if quantity.is_zero() {
        return 0;
    }
    let magnitude = quantity.scientific_exponent();
    let exponent = exponent_for_magnitude(magnitude, resolved.notation, compact);
    let mut scaled = quantity.clone();
    // ComputeExponent operates on the absolute value.
    scaled.negative = false;
    scaled.exponent -= exponent;
    let rounded = format_numeric_to_string(&scaled, resolved);
    match rounded.scientific_exponent {
        None => exponent,
        Some(rounded_magnitude) if rounded_magnitude == magnitude - exponent => exponent,
        Some(_) => exponent_for_magnitude(magnitude + 1, resolved.notation, compact),
    }
}

/// Sign category used to pick the locale pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SignCategory {
    Positive,
    PositiveZero,
    Negative,
    NegativeZero,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PatternKind {
    Positive,
    Zero,
    Negative,
}

fn select_pattern(sign_display: SignDisplay, category: SignCategory) -> PatternKind {
    match sign_display {
        SignDisplay::Auto => match category {
            SignCategory::Positive | SignCategory::PositiveZero => PatternKind::Zero,
            SignCategory::Negative | SignCategory::NegativeZero => PatternKind::Negative,
        },
        SignDisplay::Always => match category {
            SignCategory::Positive | SignCategory::PositiveZero => PatternKind::Positive,
            SignCategory::Negative | SignCategory::NegativeZero => PatternKind::Negative,
        },
        SignDisplay::ExceptZero => match category {
            SignCategory::PositiveZero | SignCategory::NegativeZero => PatternKind::Zero,
            SignCategory::Positive => PatternKind::Positive,
            SignCategory::Negative => PatternKind::Negative,
        },
        SignDisplay::Negative => match category {
            SignCategory::Negative => PatternKind::Negative,
            _ => PatternKind::Zero,
        },
        SignDisplay::Never => PatternKind::Zero,
    }
}

fn currency_text(currency: &CurrencyData, display: CurrencyDisplay) -> Option<&str> {
    match display {
        CurrencyDisplay::Code => Some(&currency.code),
        CurrencyDisplay::Symbol => Some(&currency.symbol),
        CurrencyDisplay::FormalSymbol => Some(&currency.formal_symbol),
        CurrencyDisplay::NarrowSymbol => Some(&currency.narrow_symbol),
        CurrencyDisplay::Name => Some(&currency.name),
        CurrencyDisplay::Never => None,
    }
}

fn unit_text(unit: &UnitData, display: UnitDisplay) -> &str {
    match display {
        UnitDisplay::Short => &unit.short,
        UnitDisplay::Narrow => &unit.narrow,
        UnitDisplay::Long => &unit.long,
    }
}

fn localize_digits(text: &str, symbols: &NumberSymbols) -> String {
    let mut localized = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_digit() {
            localized.push_str(&symbols.digits[(byte - b'0') as usize]);
        } else {
            localized.push(byte as char);
        }
    }
    localized
}

fn group_integer(
    text: &str,
    use_grouping: UseGrouping,
    secondary: usize,
    min_two: bool,
) -> Vec<&str> {
    let length = text.len();
    let should_group = match use_grouping {
        UseGrouping::False => false,
        UseGrouping::Min2 => length >= 5,
        UseGrouping::Auto if min_two => length >= 5,
        UseGrouping::Auto | UseGrouping::Always => length >= 4,
    };
    if !should_group {
        return vec![text];
    }
    let (prefix, last) = text.split_at(length - 3);
    let mut groups: Vec<_> = (0..prefix.len())
        .step_by(secondary)
        .map(|offset| {
            let end = prefix.len() - offset;
            &prefix[end.saturating_sub(secondary)..end]
        })
        .rev()
        .collect();
    groups.push(last);
    groups
}

fn number_parts(
    formatted: &str,
    resolved: &ResolvedNumberFormat,
    symbols: &NumberSymbols,
    secondary: usize,
    min_two: bool,
) -> Vec<Part> {
    let (integer, fraction) = match formatted.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (formatted, None),
    };
    let mut parts = Vec::new();
    let groups = group_integer(integer, resolved.use_grouping, secondary, min_two);
    for (index, group) in groups.iter().enumerate() {
        if index > 0 {
            parts.push(Part {
                kind: PartType::Group,
                value: symbols.group.clone(),
            });
        }
        parts.push(Part {
            kind: PartType::Integer,
            value: localize_digits(group, symbols),
        });
    }
    if let Some(fraction) = fraction {
        parts.push(Part {
            kind: PartType::Decimal,
            value: symbols.decimal.clone(),
        });
        parts.push(Part {
            kind: PartType::Fraction,
            value: localize_digits(fraction, symbols),
        });
    }
    parts
}

/// The numeric field before currency, unit and compact affixes. The unlocalized
/// coefficient retains visible fractional zeros for plural selection.
pub(crate) struct NumericParts {
    pub(crate) parts: Vec<Part>,
    pub(crate) coefficient: Option<String>,
    pub(crate) exponent: i32,
    pub(crate) pattern: PatternKind,
}

impl ResolvedNumberFormat {
    /// Scales and rounds a finite quantity, returning the coefficient text and
    /// the notation exponent used by scientific, engineering or compact form.
    fn numeric_layout(
        &self,
        quantity: &DecimalQuantity,
        compact: &impl Fn(i32) -> i32,
    ) -> Result<NumericLayout, NumberFormatError> {
        let mut scaled = quantity.clone();
        if self.style == Style::Percent {
            scaled.exponent = scaled
                .exponent
                .checked_add(2)
                .ok_or(NumberFormatError::InvalidInput("exponent overflow"))?;
        }
        let exponent = if matches!(
            self.notation,
            Notation::Scientific | Notation::Engineering | Notation::Compact
        ) {
            let exponent = compute_exponent(&scaled, self, compact);
            scaled.exponent -= exponent;
            exponent
        } else {
            0
        };
        let formatted = format_numeric_to_string(&scaled, self);
        let category = if formatted.zero {
            if formatted.negative {
                SignCategory::NegativeZero
            } else {
                SignCategory::PositiveZero
            }
        } else if formatted.negative {
            SignCategory::Negative
        } else {
            SignCategory::Positive
        };
        Ok(NumericLayout {
            string: formatted.string,
            exponent,
            category,
        })
    }

    pub(crate) fn numeric_parts(
        &self,
        input: NumberInput<'_>,
        symbols: &NumberSymbols,
        grouping: (usize, bool),
        compact: impl Fn(i32) -> i32,
    ) -> Result<NumericParts, NumberFormatError> {
        let quantity = DecimalQuantity::from_input(input)?;
        let mut coefficient = None;
        let mut exponent = 0_i32;

        let (number, category) = match quantity.category {
            InputCategory::Nan => (
                vec![Part {
                    kind: PartType::Nan,
                    value: symbols.nan.clone(),
                }],
                SignCategory::PositiveZero,
            ),
            InputCategory::PositiveInfinity => (
                vec![Part {
                    kind: PartType::Infinity,
                    value: symbols.infinity.clone(),
                }],
                SignCategory::Positive,
            ),
            InputCategory::NegativeInfinity => (
                vec![Part {
                    kind: PartType::Infinity,
                    value: symbols.infinity.clone(),
                }],
                SignCategory::Negative,
            ),
            InputCategory::Finite => {
                let layout = self.numeric_layout(&quantity, &compact)?;
                exponent = layout.exponent;
                let parts = number_parts(&layout.string, self, symbols, grouping.0, grouping.1);
                coefficient = Some(layout.string);
                (parts, layout.category)
            }
        };

        let pattern = select_pattern(self.sign_display, category);
        let mut numeric = number;
        if coefficient.is_some()
            && matches!(self.notation, Notation::Scientific | Notation::Engineering)
        {
            numeric.push(Part {
                kind: PartType::ExponentSeparator,
                value: symbols.exponent_separator.clone(),
            });
            let mut magnitude = exponent;
            if magnitude < 0 {
                numeric.push(Part {
                    kind: PartType::ExponentMinusSign,
                    value: symbols.exponent_minus_sign.clone(),
                });
                magnitude = -magnitude;
            }
            numeric.push(Part {
                kind: PartType::ExponentInteger,
                value: localize_digits(&magnitude.to_string(), symbols),
            });
        }
        Ok(NumericParts {
            parts: numeric,
            coefficient,
            exponent,
            pattern,
        })
    }
}

impl NumberFormat {
    fn compact_exponent(&self, magnitude: i32) -> i32 {
        self.data
            .compact
            .as_ref()
            .map_or(0, |c| c.exponent_for_magnitude(magnitude))
    }

    /// Formats a value with `PartitionNumberPattern`.
    pub fn format_to_parts(&self, input: NumberInput<'_>) -> Result<Vec<Part>, NumberFormatError> {
        let NumericParts {
            parts: mut numeric,
            coefficient,
            exponent,
            pattern,
        } = self
            .resolved
            .numeric_parts(input, &self.symbols, (3, false), |m| {
                self.compact_exponent(m)
            })?;
        let finite = coefficient.is_some();
        let mut parts = Vec::new();
        if finite
            && self.resolved.notation == Notation::Compact
            && exponent != 0
            && let Some(compact) = &self.data.compact
            && let Some(suffix) = compact.suffix(exponent, self.resolved.compact_display)
        {
            numeric.push(Part {
                kind: PartType::Compact,
                value: suffix.to_owned(),
            });
        }
        if self.resolved.style == Style::Percent {
            numeric.push(Part {
                kind: PartType::PercentSign,
                value: self.symbols.percent_sign.clone(),
            });
        }

        let accounting_negative = self.resolved.style == Style::Currency
            && self.resolved.currency_sign == CurrencySign::Accounting
            && pattern == PatternKind::Negative;

        if accounting_negative {
            let currency = self
                .data
                .currency
                .as_ref()
                .ok_or(NumberFormatError::Unsupported(
                    "currency style requires explicit currency data",
                ))?;
            parts.push(Part {
                kind: PartType::Literal,
                value: currency.accounting_prefix.clone(),
            });
        } else {
            match pattern {
                PatternKind::Positive => parts.push(Part {
                    kind: PartType::PlusSign,
                    value: self.symbols.plus_sign.clone(),
                }),
                PatternKind::Negative => parts.push(Part {
                    kind: PartType::MinusSign,
                    value: self.symbols.minus_sign.clone(),
                }),
                PatternKind::Zero => {}
            }
        }

        if self.resolved.style == Style::Currency {
            let currency = self
                .data
                .currency
                .as_ref()
                .ok_or(NumberFormatError::Unsupported(
                    "currency style requires explicit currency data",
                ))?;
            if let Some(text) = currency_text(currency, self.resolved.currency_display)
                && currency.position == CurrencyPosition::Prefix
            {
                parts.push(Part {
                    kind: PartType::Currency,
                    value: text.to_owned(),
                });
            }
        }
        if self.resolved.style == Style::Unit {
            let unit = self
                .data
                .unit
                .as_ref()
                .ok_or(NumberFormatError::Unsupported(
                    "unit style requires explicit unit data",
                ))?;
            if unit.position == UnitPosition::Prefix {
                parts.push(Part {
                    kind: PartType::Unit,
                    value: unit_text(unit, self.resolved.unit_display).to_owned(),
                });
            }
        }

        parts.extend(numeric);

        if self.resolved.style == Style::Currency {
            let currency = self
                .data
                .currency
                .as_ref()
                .ok_or(NumberFormatError::Unsupported(
                    "currency style requires explicit currency data",
                ))?;
            if let Some(text) = currency_text(currency, self.resolved.currency_display)
                && currency.position == CurrencyPosition::Suffix
            {
                parts.push(Part {
                    kind: PartType::Currency,
                    value: text.to_owned(),
                });
            }
        }
        if self.resolved.style == Style::Unit {
            let unit = self
                .data
                .unit
                .as_ref()
                .ok_or(NumberFormatError::Unsupported(
                    "unit style requires explicit unit data",
                ))?;
            if unit.position == UnitPosition::Suffix {
                parts.push(Part {
                    kind: PartType::Unit,
                    value: unit_text(unit, self.resolved.unit_display).to_owned(),
                });
            }
        }
        if accounting_negative {
            let currency = self
                .data
                .currency
                .as_ref()
                .ok_or(NumberFormatError::Unsupported(
                    "currency style requires explicit currency data",
                ))?;
            parts.push(Part {
                kind: PartType::Literal,
                value: currency.accounting_suffix.clone(),
            });
        }
        Ok(parts)
    }

    /// Formats a value and joins the parts.
    pub fn format(&self, input: NumberInput<'_>) -> Result<String, NumberFormatError> {
        Ok(self
            .format_to_parts(input)?
            .into_iter()
            .map(|part| part.value)
            .collect())
    }

    /// Formats a range and joins the parts.
    pub fn format_range(
        &self,
        start: NumberInput<'_>,
        end: NumberInput<'_>,
    ) -> Result<String, NumberFormatError> {
        Ok(self
            .format_range_to_parts(start, end)?
            .into_iter()
            .map(|part| part.part.value)
            .collect())
    }

    /// Formats a range with per-part source attribution.
    ///
    /// This follows `PartitionNumberRangePattern`: NaN endpoints are rejected,
    /// equal formatted endpoints produce the approximately-signed shared
    /// result, and otherwise the start parts, a shared range separator and the
    /// end parts are returned. `CollapseNumberRange` is the identity here; the
    /// specification guarantees that returning the list unmodified is correct,
    /// so no locale-specific prefix collapsing is invented.
    pub fn format_range_to_parts(
        &self,
        start: NumberInput<'_>,
        end: NumberInput<'_>,
    ) -> Result<Vec<RangePart>, NumberFormatError> {
        let start_quantity = DecimalQuantity::from_input(start)?;
        let end_quantity = DecimalQuantity::from_input(end)?;
        if start_quantity.category == InputCategory::Nan
            || end_quantity.category == InputCategory::Nan
        {
            return Err(NumberFormatError::Range("Passed numbers are out of range"));
        }

        let start_parts = self.format_to_parts(start)?;
        let end_parts = self.format_to_parts(end)?;
        let start_text: String = start_parts.iter().map(|part| part.value.as_str()).collect();
        let end_text: String = end_parts.iter().map(|part| part.value.as_str()).collect();

        if start_text == end_text {
            let mut parts: Vec<RangePart> = start_parts
                .into_iter()
                .map(|part| RangePart {
                    part,
                    source: RangeSource::Shared,
                })
                .collect();
            if !self.symbols.approximately_sign.is_empty() {
                parts.insert(
                    0,
                    RangePart {
                        part: Part {
                            kind: PartType::ApproximatelySign,
                            value: self.symbols.approximately_sign.clone(),
                        },
                        source: RangeSource::Shared,
                    },
                );
            }
            return Ok(parts);
        }

        let mut parts: Vec<RangePart> = start_parts
            .into_iter()
            .map(|part| RangePart {
                part,
                source: RangeSource::StartRange,
            })
            .collect();
        parts.push(RangePart {
            part: Part {
                kind: PartType::Literal,
                value: self.symbols.range_separator.clone(),
            },
            source: RangeSource::Shared,
        });
        parts.extend(end_parts.into_iter().map(|part| RangePart {
            part,
            source: RangeSource::EndRange,
        }));
        Ok(parts)
    }

    /// Resolves decimal plural operands and a category from an explicit
    /// fixture. No locale plural rules are embedded in this core.
    pub fn resolve_plural(
        &self,
        input: NumberInput<'_>,
        plural_type: PluralType,
        fixture: &PluralFixture,
    ) -> Result<PluralResult, NumberFormatError> {
        fixture.validate()?;
        let quantity = DecimalQuantity::from_input(input)?;
        match quantity.category {
            InputCategory::Nan => Ok(PluralResult {
                category: PluralCategory::Other,
                formatted: self.symbols.nan.clone(),
                operands: None,
            }),
            InputCategory::PositiveInfinity => Ok(PluralResult {
                category: PluralCategory::Other,
                formatted: self.symbols.infinity.clone(),
                operands: None,
            }),
            InputCategory::NegativeInfinity => Ok(PluralResult {
                category: PluralCategory::Other,
                formatted: format!("{}{}", self.symbols.minus_sign, self.symbols.infinity),
                operands: None,
            }),
            InputCategory::Finite => {
                let layout = self
                    .resolved
                    .numeric_layout(&quantity, &|m| self.compact_exponent(m))?;
                let compact_exponent = if self.resolved.notation == Notation::Compact {
                    layout.exponent
                } else {
                    0
                };
                let operands =
                    PluralOperands::from_decimal_string(&layout.string, compact_exponent)?;
                let category = fixture.select(plural_type, &operands);
                Ok(PluralResult {
                    category,
                    formatted: layout.string,
                    operands: Some(operands),
                })
            }
        }
    }

    /// Resolves a plural range from an explicit rule set.
    ///
    /// NaN endpoints are rejected. Equal formatted endpoints keep the start
    /// category, matching `ResolvePluralRange`; otherwise the explicit range
    /// record or the supplied default is used.
    pub fn resolve_plural_range(
        &self,
        start: NumberInput<'_>,
        end: NumberInput<'_>,
        plural_type: PluralType,
        rules: &PluralRules,
    ) -> Result<PluralRangeResult, NumberFormatError> {
        rules.validate()?;
        let start_quantity = DecimalQuantity::from_input(start)?;
        let end_quantity = DecimalQuantity::from_input(end)?;
        if start_quantity.category == InputCategory::Nan
            || end_quantity.category == InputCategory::Nan
        {
            return Err(NumberFormatError::Range("Passed numbers are out of range"));
        }
        let start_result = self.resolve_plural(start, plural_type, rules.fixture(plural_type))?;
        let end_result = self.resolve_plural(end, plural_type, rules.fixture(plural_type))?;
        let category = if start_result.formatted == end_result.formatted {
            start_result.category
        } else {
            rules.select_range(plural_type, start_result.category, end_result.category)
        };
        Ok(PluralRangeResult {
            category,
            start: start_result,
            end: end_result,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decimal_options() -> NumberFormatOptions {
        NumberFormatOptions::default()
    }

    struct TestSource {
        values: Vec<(OptionKey, OptionValue)>,
        log: Vec<OptionKey>,
        fail_at: Option<OptionKey>,
    }

    impl TestSource {
        fn new(values: Vec<(OptionKey, OptionValue)>) -> Self {
            Self {
                values,
                log: Vec::new(),
                fail_at: None,
            }
        }
    }

    impl OptionSource for TestSource {
        fn get(&mut self, key: OptionKey) -> Result<Option<OptionValue>, NumberFormatError> {
            self.log.push(key);
            if self.fail_at == Some(key) {
                return Err(NumberFormatError::InvalidInput("callback failed"));
            }
            Ok(self
                .values
                .iter()
                .find(|(candidate, _)| *candidate == key)
                .map(|(_, value)| value.clone()))
        }
    }

    const FULL_ACCESS_ORDER: [OptionKey; 19] = [
        OptionKey::Style,
        OptionKey::Currency,
        OptionKey::CurrencyDisplay,
        OptionKey::CurrencySign,
        OptionKey::Unit,
        OptionKey::UnitDisplay,
        OptionKey::Notation,
        OptionKey::MinimumIntegerDigits,
        OptionKey::MinimumFractionDigits,
        OptionKey::MaximumFractionDigits,
        OptionKey::MinimumSignificantDigits,
        OptionKey::MaximumSignificantDigits,
        OptionKey::RoundingIncrement,
        OptionKey::RoundingMode,
        OptionKey::RoundingPriority,
        OptionKey::TrailingZeroDisplay,
        OptionKey::CompactDisplay,
        OptionKey::UseGrouping,
        OptionKey::SignDisplay,
    ];

    #[test]
    fn option_source_reads_in_constructor_order() {
        let mut source = TestSource::new(vec![(
            OptionKey::Style,
            OptionValue::String(String::from("currency")),
        )]);
        let options = NumberFormatOptions::from_source(&mut source).unwrap();
        assert_eq!(source.log, FULL_ACCESS_ORDER);
        assert_eq!(options.style, Some(Style::Currency));

        let mut decimal = TestSource::new(vec![]);
        NumberFormatOptions::from_source(&mut decimal).unwrap();
        let mut expected = FULL_ACCESS_ORDER.to_vec();
        expected.remove(1);
        assert_eq!(decimal.log, expected);
    }

    #[test]
    fn option_source_stops_on_callback_error() {
        let mut source = TestSource::new(vec![]);
        source.fail_at = Some(OptionKey::RoundingMode);
        assert!(matches!(
            NumberFormatOptions::from_source(&mut source),
            Err(NumberFormatError::InvalidInput(_))
        ));
        assert_eq!(source.log.last(), Some(&OptionKey::RoundingMode));
        assert_eq!(source.log.len(), 13);
    }

    #[test]
    fn option_source_parses_values_and_validates_ranges() {
        let mut source = TestSource::new(vec![
            (
                OptionKey::Style,
                OptionValue::String(String::from("percent")),
            ),
            (OptionKey::MinimumFractionDigits, OptionValue::Integer(2)),
            (OptionKey::MaximumFractionDigits, OptionValue::Integer(2)),
            (OptionKey::RoundingIncrement, OptionValue::Integer(5)),
            (
                OptionKey::RoundingMode,
                OptionValue::String(String::from("halfEven")),
            ),
            (
                OptionKey::SignDisplay,
                OptionValue::String(String::from("always")),
            ),
            (OptionKey::UseGrouping, OptionValue::Boolean(false)),
        ]);
        let options = NumberFormatOptions::from_source(&mut source).unwrap();
        assert_eq!(options.style, Some(Style::Percent));
        assert_eq!(options.minimum_fraction_digits, Some(2));
        assert_eq!(options.maximum_fraction_digits, Some(2));
        assert_eq!(options.rounding_increment, Some(5));
        assert_eq!(options.rounding_mode, Some(RoundingMode::HalfEven));
        assert_eq!(options.sign_display, Some(SignDisplay::Always));
        assert_eq!(options.use_grouping, Some(UseGrouping::False));

        let mut bad_enum = TestSource::new(vec![(
            OptionKey::Style,
            OptionValue::String(String::from("bogus")),
        )]);
        assert!(matches!(
            NumberFormatOptions::from_source(&mut bad_enum),
            Err(NumberFormatError::Range(_))
        ));

        let mut bad_type = TestSource::new(vec![(OptionKey::Style, OptionValue::Integer(1))]);
        assert!(matches!(
            NumberFormatOptions::from_source(&mut bad_type),
            Err(NumberFormatError::Type(_))
        ));

        let mut early_range = TestSource::new(vec![(
            OptionKey::MinimumIntegerDigits,
            OptionValue::Integer(0),
        )]);
        assert!(matches!(
            NumberFormatOptions::from_source(&mut early_range),
            Err(NumberFormatError::Range(_))
        ));
        assert_eq!(
            early_range.log.last(),
            Some(&OptionKey::MinimumIntegerDigits)
        );

        let mut late_range = TestSource::new(vec![(
            OptionKey::MaximumFractionDigits,
            OptionValue::Integer(101),
        )]);
        assert!(matches!(
            NumberFormatOptions::from_source(&mut late_range),
            Err(NumberFormatError::Range(_))
        ));
        assert_eq!(late_range.log.len(), 18);
    }

    #[test]
    fn option_source_end_to_end_with_explicit_data() {
        let data = NumberFormatData {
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
            compact: None,
        };

        let mut source = TestSource::new(vec![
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
            NumberFormat::from_source(&mut source, NumberSymbols::en_us(), data.clone()).unwrap();
        assert_eq!(format.resolved().currency.as_deref(), Some("USD"));
        assert_eq!(format.format(NumberInput::Number(-1.0)).unwrap(), "($1.00)");

        let mut mismatch = TestSource::new(vec![
            (
                OptionKey::Style,
                OptionValue::String(String::from("currency")),
            ),
            (
                OptionKey::Currency,
                OptionValue::String(String::from("EUR")),
            ),
        ]);
        assert!(matches!(
            NumberFormat::from_source(&mut mismatch, NumberSymbols::en_us(), data.clone()),
            Err(NumberFormatError::Unsupported(_))
        ));

        let mut unit = TestSource::new(vec![(
            OptionKey::Style,
            OptionValue::String(String::from("unit")),
        )]);
        let format = NumberFormat::from_source(&mut unit, NumberSymbols::en_us(), data).unwrap();
        assert_eq!(format.resolved().unit.as_deref(), Some("meter-per-second"));
        assert_eq!(format.format(NumberInput::Number(5.0)).unwrap(), "5 m/s");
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

    fn format_number(value: f64, options: NumberFormatOptions) -> String {
        NumberFormat::new(options)
            .unwrap()
            .format(NumberInput::Number(value))
            .unwrap()
    }

    fn options_with(update: impl FnOnce(&mut NumberFormatOptions)) -> NumberFormatOptions {
        let mut options = NumberFormatOptions::default();
        update(&mut options);
        options
    }

    #[test]
    fn standard_formatting_and_grouping() {
        assert_eq!(
            format_number(299_792_458.0, NumberFormatOptions::default()),
            "299,792,458"
        );
        assert_eq!(format_number(0.0, NumberFormatOptions::default()), "0");
        assert_eq!(format_number(-0.0, NumberFormatOptions::default()), "-0");
        assert_eq!(
            format_number(1234.5678, NumberFormatOptions::default()),
            "1,234.568"
        );
        assert_eq!(format_number(0.1, NumberFormatOptions::default()), "0.1");
        assert_eq!(
            format_number(
                1234.0,
                options_with(|options| options.use_grouping = Some(UseGrouping::False))
            ),
            "1234"
        );
        assert_eq!(
            format_number(
                1234.0,
                options_with(|options| options.use_grouping = Some(UseGrouping::Min2))
            ),
            "1234"
        );
        assert_eq!(
            format_number(
                12345.0,
                options_with(|options| options.use_grouping = Some(UseGrouping::Min2))
            ),
            "12,345"
        );
    }

    #[test]
    fn integer_padding_fraction_digits_and_strip_if_integer() {
        assert_eq!(
            format_number(
                5.0,
                options_with(|options| options.minimum_integer_digits = Some(3))
            ),
            "005"
        );
        assert_eq!(
            format_number(
                1.5,
                options_with(|options| options.minimum_fraction_digits = Some(2))
            ),
            "1.50"
        );
        assert_eq!(
            format_number(
                1.5,
                options_with(|options| options.maximum_fraction_digits = Some(0))
            ),
            "2"
        );
        assert_eq!(
            format_number(
                1.0,
                options_with(|options| {
                    options.minimum_fraction_digits = Some(2);
                    options.maximum_fraction_digits = Some(2);
                    options.trailing_zero_display = Some(TrailingZeroDisplay::StripIfInteger);
                })
            ),
            "1"
        );
        assert_eq!(
            format_number(
                1.0,
                options_with(|options| {
                    options.minimum_fraction_digits = Some(2);
                    options.maximum_fraction_digits = Some(2);
                })
            ),
            "1.00"
        );
    }

    #[test]
    fn significant_digits_and_rounding_priority() {
        assert_eq!(
            format_number(
                1234.0,
                options_with(|options| options.maximum_significant_digits = Some(2))
            ),
            "1,200"
        );
        assert_eq!(
            format_number(
                1234.0,
                options_with(|options| {
                    options.minimum_significant_digits = Some(5);
                    options.maximum_significant_digits = Some(5);
                })
            ),
            "1,234.0"
        );

        let more = options_with(|options| {
            options.minimum_significant_digits = Some(1);
            options.maximum_significant_digits = Some(2);
            options.minimum_fraction_digits = Some(0);
            options.maximum_fraction_digits = Some(5);
            options.rounding_priority = Some(RoundingPriority::MorePrecision);
        });
        assert_eq!(format_number(1234.5678, more), "1,234.5678");

        let less = options_with(|options| {
            options.minimum_significant_digits = Some(1);
            options.maximum_significant_digits = Some(2);
            options.minimum_fraction_digits = Some(0);
            options.maximum_fraction_digits = Some(5);
            options.rounding_priority = Some(RoundingPriority::LessPrecision);
        });
        assert_eq!(format_number(1234.5678, less), "1,200");
    }

    #[test]
    fn all_rounding_modes_choose_the_expected_bracket() {
        let expectations = [
            (RoundingMode::Ceil, "3", "-2"),
            (RoundingMode::Floor, "2", "-3"),
            (RoundingMode::Expand, "3", "-3"),
            (RoundingMode::Trunc, "2", "-2"),
            (RoundingMode::HalfCeil, "3", "-2"),
            (RoundingMode::HalfFloor, "2", "-3"),
            (RoundingMode::HalfExpand, "3", "-3"),
            (RoundingMode::HalfTrunc, "2", "-2"),
            (RoundingMode::HalfEven, "2", "-2"),
        ];
        for (mode, positive, negative) in expectations {
            let options = options_with(|options| {
                options.rounding_mode = Some(mode);
                options.maximum_fraction_digits = Some(0);
            });
            assert_eq!(format_number(2.5, options.clone()), positive, "{mode:?}");
            assert_eq!(format_number(-2.5, options), negative, "{mode:?}");
        }
    }

    #[test]
    fn rounding_increment_rounds_to_the_grid() {
        let grid = options_with(|options| {
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
            options.rounding_increment = Some(5);
        });
        assert_eq!(format_number(1.234, grid.clone()), "1.25");
        assert_eq!(format_number(1.22, grid), "1.20");
    }

    #[test]
    fn sign_display_covers_zero_and_non_finite() {
        let expectations = [
            (
                SignDisplay::Auto,
                ["5", "-5", "0", "-0", "NaN", "\u{221e}", "-\u{221e}"],
            ),
            (
                SignDisplay::Never,
                ["5", "5", "0", "0", "NaN", "\u{221e}", "\u{221e}"],
            ),
            (
                SignDisplay::Always,
                ["+5", "-5", "+0", "-0", "+NaN", "+\u{221e}", "-\u{221e}"],
            ),
            (
                SignDisplay::ExceptZero,
                ["+5", "-5", "0", "0", "NaN", "+\u{221e}", "-\u{221e}"],
            ),
            (
                SignDisplay::Negative,
                ["5", "-5", "0", "0", "NaN", "\u{221e}", "-\u{221e}"],
            ),
        ];
        for (sign_display, expected) in expectations {
            let options = options_with(|options| options.sign_display = Some(sign_display));
            let values = [
                5.0,
                -5.0,
                0.0,
                -0.0,
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ];
            for (value, expected) in values.into_iter().zip(expected) {
                assert_eq!(
                    format_number(value, options.clone()),
                    expected,
                    "{sign_display:?} {value}"
                );
            }
        }
    }

    #[test]
    fn percent_style_scales_and_appends_the_sign() {
        assert_eq!(
            format_number(
                0.55,
                options_with(|options| {
                    options.style = Some(Style::Percent);
                    options.sign_display = Some(SignDisplay::ExceptZero);
                })
            ),
            "+55%"
        );
        assert_eq!(
            format_number(
                0.55,
                options_with(|options| options.style = Some(Style::Percent))
            ),
            "55%"
        );
        assert_eq!(
            format_number(
                -0.55,
                options_with(|options| options.style = Some(Style::Percent))
            ),
            "-55%"
        );
        assert_eq!(
            format_number(
                1.5,
                options_with(|options| {
                    options.style = Some(Style::Percent);
                    options.minimum_fraction_digits = Some(2);
                })
            ),
            "150.00%"
        );
        assert_eq!(
            format_number(
                f64::NAN,
                options_with(|options| options.style = Some(Style::Percent))
            ),
            "NaN%"
        );
    }

    fn usd() -> CurrencyData {
        CurrencyData {
            code: String::from("USD"),
            symbol: String::from("$"),
            formal_symbol: String::from("US$"),
            narrow_symbol: String::from("$"),
            name: String::from("US dollars"),
            digits: 2,
            position: CurrencyPosition::Prefix,
            accounting_prefix: String::from("("),
            accounting_suffix: String::from(")"),
        }
    }

    fn currency_format(options: NumberFormatOptions, currency: CurrencyData) -> NumberFormat {
        NumberFormat::with_data(
            options,
            NumberSymbols::en_us(),
            NumberFormatData {
                currency: Some(currency),
                unit: None,
                compact: None,
            },
        )
        .unwrap()
    }

    #[test]
    fn currency_style_uses_explicit_data_and_digits() {
        let format = currency_format(
            options_with(|options| options.style = Some(Style::Currency)),
            usd(),
        );
        assert_eq!(
            format.format(NumberInput::Number(1234.5)).unwrap(),
            "$1,234.50"
        );
        assert_eq!(
            format.format(NumberInput::Number(-1234.5)).unwrap(),
            "-$1,234.50"
        );
        assert!(
            format
                .format(NumberInput::Number(1234.5))
                .unwrap()
                .contains('$')
        );

        let rounded = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.maximum_fraction_digits = Some(0);
            }),
            usd(),
        );
        assert_eq!(
            rounded.format(NumberInput::Number(1234.5)).unwrap(),
            "$1,235"
        );

        let code = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.currency_display = Some(CurrencyDisplay::Code);
            }),
            usd(),
        );
        assert_eq!(code.format(NumberInput::Number(1.0)).unwrap(), "USD1.00");
        let name = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.currency_display = Some(CurrencyDisplay::Name);
            }),
            usd(),
        );
        assert_eq!(
            name.format(NumberInput::Number(1.0)).unwrap(),
            "US dollars1.00"
        );
        let formal = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.currency_display = Some(CurrencyDisplay::FormalSymbol);
            }),
            usd(),
        );
        assert_eq!(formal.format(NumberInput::Number(1.0)).unwrap(), "US$1.00");
        let hidden = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.currency_display = Some(CurrencyDisplay::Never);
            }),
            usd(),
        );
        assert_eq!(hidden.format(NumberInput::Number(1.0)).unwrap(), "1.00");
        assert!(
            hidden
                .format_to_parts(NumberInput::Number(1.0))
                .unwrap()
                .iter()
                .all(|part| part.kind != PartType::Currency)
        );
    }

    #[test]
    fn currency_accounting_and_suffix_positions() {
        let accounting = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.currency_sign = Some(CurrencySign::Accounting);
            }),
            usd(),
        );
        assert_eq!(
            accounting.format(NumberInput::Number(-1234.5)).unwrap(),
            "($1,234.50)"
        );
        assert_eq!(
            accounting.format(NumberInput::Number(1234.5)).unwrap(),
            "$1,234.50"
        );

        let always = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.sign_display = Some(SignDisplay::Always);
            }),
            usd(),
        );
        assert_eq!(always.format(NumberInput::Number(1.0)).unwrap(), "+$1.00");

        let mut suffix = usd();
        suffix.position = CurrencyPosition::Suffix;
        let suffix = currency_format(
            options_with(|options| options.style = Some(Style::Currency)),
            suffix,
        );
        assert_eq!(suffix.format(NumberInput::Number(1.0)).unwrap(), "1.00$");

        let parts = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.currency_sign = Some(CurrencySign::Accounting);
            }),
            usd(),
        )
        .format_to_parts(NumberInput::Number(-1.0))
        .unwrap();
        assert_eq!(parts.first().unwrap().kind, PartType::Literal);
        assert_eq!(parts.last().unwrap().kind, PartType::Literal);
        assert!(parts.iter().any(|part| part.kind == PartType::Currency));
    }

    fn meter_per_second() -> UnitData {
        UnitData {
            numerator: String::from("meter"),
            denominator: Some(String::from("second")),
            short: String::from(" m/s"),
            narrow: String::from(" m/s"),
            long: String::from(" meters per second"),
            position: UnitPosition::Suffix,
        }
    }

    #[test]
    fn unit_style_uses_explicit_display_strings() {
        let format = NumberFormat::with_data(
            options_with(|options| options.style = Some(Style::Unit)),
            NumberSymbols::en_us(),
            NumberFormatData {
                currency: None,
                unit: Some(meter_per_second()),
                compact: None,
            },
        )
        .unwrap();
        assert_eq!(
            format.format(NumberInput::Number(299_792_458.0)).unwrap(),
            "299,792,458 m/s"
        );

        let long = NumberFormat::with_data(
            options_with(|options| {
                options.style = Some(Style::Unit);
                options.unit_display = Some(UnitDisplay::Long);
            }),
            NumberSymbols::en_us(),
            NumberFormatData {
                currency: None,
                unit: Some(meter_per_second()),
                compact: None,
            },
        )
        .unwrap();
        assert_eq!(
            long.format(NumberInput::Number(1.0)).unwrap(),
            "1 meters per second"
        );

        let mut prefix = meter_per_second();
        prefix.numerator = String::from("kilogram");
        prefix.denominator = None;
        prefix.short = String::from("kg ");
        prefix.narrow = String::from("kg ");
        prefix.long = String::from("kilograms ");
        prefix.position = UnitPosition::Prefix;
        let prefixed = NumberFormat::with_data(
            options_with(|options| options.style = Some(Style::Unit)),
            NumberSymbols::en_us(),
            NumberFormatData {
                currency: None,
                unit: Some(prefix),
                compact: None,
            },
        )
        .unwrap();
        assert_eq!(prefixed.format(NumberInput::Number(5.0)).unwrap(), "kg 5");
    }

    #[test]
    fn increment_trailing_zero_and_compact_interactions() {
        let increment = currency_format(
            options_with(|options| {
                options.style = Some(Style::Currency);
                options.rounding_increment = Some(5);
            }),
            usd(),
        );
        assert_eq!(
            increment.format(NumberInput::Number(1.23)).unwrap(),
            "$1.25"
        );

        let strip = compact_format(options_with(|options| {
            options.notation = Some(Notation::Compact);
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
            options.trailing_zero_display = Some(TrailingZeroDisplay::StripIfInteger);
        }));
        assert_eq!(strip.format(NumberInput::Number(1000.0)).unwrap(), "1K");

        let keep = compact_format(options_with(|options| {
            options.notation = Some(Notation::Compact);
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
        }));
        assert_eq!(keep.format(NumberInput::Number(1000.0)).unwrap(), "1.00K");
    }

    #[test]
    fn explicit_data_validation_rejects_bad_records() {
        let mut bad_currency = usd();
        bad_currency.code = String::from("us");
        assert!(matches!(
            bad_currency.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        let mut bad_digits = usd();
        bad_digits.digits = 101;
        assert!(matches!(
            bad_digits.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        let mut bad_unit = meter_per_second();
        bad_unit.numerator = String::from("meter per second");
        assert!(matches!(
            bad_unit.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        let mut long_symbols = NumberSymbols::en_us();
        long_symbols.decimal = "x".repeat(MAX_DATA_STRING_LEN + 1);
        assert!(matches!(
            long_symbols.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        assert!(matches!(
            NumberFormat::with_data(
                options_with(|options| options.style = Some(Style::Currency)),
                NumberSymbols::en_us(),
                NumberFormatData {
                    currency: Some(bad_digits),
                    unit: None,
                    compact: None,
                },
            ),
            Err(NumberFormatError::InvalidInput(_))
        ));
    }

    fn compact_data() -> CompactData {
        CompactData {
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
        }
    }

    fn compact_format(options: NumberFormatOptions) -> NumberFormat {
        NumberFormat::with_data(
            options,
            NumberSymbols::en_us(),
            NumberFormatData {
                currency: None,
                unit: None,
                compact: Some(compact_data()),
            },
        )
        .unwrap()
    }

    #[test]
    fn compact_notation_uses_explicit_records() {
        let format = compact_format(options_with(|options| {
            options.notation = Some(Notation::Compact);
        }));
        assert_eq!(format.format(NumberInput::Number(999.0)).unwrap(), "999");
        assert_eq!(format.format(NumberInput::Number(1000.0)).unwrap(), "1K");
        assert_eq!(format.format(NumberInput::Number(1234.0)).unwrap(), "1.2K");
        assert_eq!(
            format.format(NumberInput::Number(1_234_567.0)).unwrap(),
            "1.2M"
        );
        assert_eq!(format.format(NumberInput::Number(999_999.0)).unwrap(), "1M");

        let long = compact_format(options_with(|options| {
            options.notation = Some(Notation::Compact);
            options.compact_display = Some(CompactDisplay::Long);
        }));
        assert_eq!(
            long.format(NumberInput::Number(1234.0)).unwrap(),
            "1.2 thousand"
        );

        let fractions = compact_format(options_with(|options| {
            options.notation = Some(Notation::Compact);
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
        }));
        assert_eq!(
            fractions.format(NumberInput::Number(1234.0)).unwrap(),
            "1.23K"
        );
    }

    #[test]
    fn compact_parts_and_validation() {
        let format = compact_format(options_with(|options| {
            options.notation = Some(Notation::Compact);
        }));
        let parts = format.format_to_parts(NumberInput::Number(1234.0)).unwrap();
        assert!(
            parts
                .iter()
                .any(|part| { part.kind == PartType::Compact && part.value == "K" })
        );

        let mut duplicate = compact_data();
        duplicate.records[1].exponent = 3;
        assert!(matches!(
            duplicate.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        let mut misaligned = compact_data();
        misaligned.records[0].exponent = 4;
        assert!(matches!(
            misaligned.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        let too_many = CompactData {
            records: (0..=MAX_COMPACT_RECORDS as i32)
                .map(|index| CompactRecord {
                    exponent: index * 3,
                    short: String::from("x"),
                    long: String::from("x"),
                })
                .collect(),
        };
        assert!(matches!(
            too_many.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        assert!(matches!(
            NumberFormat::new(options_with(|options| {
                options.notation = Some(Notation::Compact);
            })),
            Err(NumberFormatError::Unsupported(_))
        ));
    }

    #[test]
    fn plural_operands_are_derived_from_the_formatted_decimal() {
        let one = PluralOperands::from_decimal_string("1", 0).unwrap();
        assert_eq!(
            one,
            PluralOperands {
                n: String::from("1"),
                i: String::from("1"),
                v: 0,
                w: 0,
                f: String::from("0"),
                t: String::from("0"),
                c: 0,
                e: 0,
            }
        );

        let fifty = PluralOperands::from_decimal_string("1.50", 0).unwrap();
        assert_eq!(fifty.n, "1.5");
        assert_eq!(fifty.i, "1");
        assert_eq!(fifty.v, 2);
        assert_eq!(fifty.w, 1);
        assert_eq!(fifty.f, "50");
        assert_eq!(fifty.t, "5");

        let tiny = PluralOperands::from_decimal_string("0.05", 0).unwrap();
        assert_eq!(tiny.n, "0.05");
        assert_eq!(tiny.i, "0");
        assert_eq!(tiny.v, 2);
        assert_eq!(tiny.w, 2);
        assert_eq!(tiny.f, "5");
        assert_eq!(tiny.t, "5");

        let compact = PluralOperands::from_decimal_string("1.2", 3).unwrap();
        assert_eq!(compact.c, 3);
        assert_eq!(compact.e, 3);
        assert_eq!(compact.n, "1.2");

        for bad in ["", ".", "1.2.3", "abc", "1e3"] {
            assert!(matches!(
                PluralOperands::from_decimal_string(bad, 0),
                Err(NumberFormatError::InvalidInput(_))
            ));
        }
    }

    fn plural_fixture() -> PluralFixture {
        PluralFixture {
            records: vec![
                PluralRuleRecord {
                    plural_type: PluralType::Cardinal,
                    n: String::from("1"),
                    c: 0,
                    category: PluralCategory::One,
                },
                PluralRuleRecord {
                    plural_type: PluralType::Cardinal,
                    n: String::from("2"),
                    c: 0,
                    category: PluralCategory::Other,
                },
                PluralRuleRecord {
                    plural_type: PluralType::Cardinal,
                    n: String::from("1"),
                    c: 3,
                    category: PluralCategory::Many,
                },
            ],
            default: PluralCategory::Other,
        }
    }

    #[test]
    fn plural_fixture_selects_from_rounded_operands() {
        let fixture = plural_fixture();
        fixture.validate().unwrap();
        let format = NumberFormat::new(NumberFormatOptions::default()).unwrap();

        let one = format
            .resolve_plural(NumberInput::Number(1.0), PluralType::Cardinal, &fixture)
            .unwrap();
        assert_eq!(one.category, PluralCategory::One);
        assert_eq!(one.formatted, "1");
        assert_eq!(one.operands.unwrap().n, "1");

        let negative = format
            .resolve_plural(NumberInput::Number(-1.0), PluralType::Cardinal, &fixture)
            .unwrap();
        assert_eq!(negative.category, PluralCategory::One);

        let rounded = NumberFormat::new(options_with(|options| {
            options.maximum_fraction_digits = Some(0);
        }))
        .unwrap();
        let rounded = rounded
            .resolve_plural(NumberInput::Number(1.4), PluralType::Cardinal, &fixture)
            .unwrap();
        assert_eq!(rounded.category, PluralCategory::One);

        let nan = format
            .resolve_plural(
                NumberInput::Number(f64::NAN),
                PluralType::Cardinal,
                &fixture,
            )
            .unwrap();
        assert_eq!(nan.category, PluralCategory::Other);
        assert!(nan.operands.is_none());
    }

    #[test]
    fn compact_plural_operands_use_the_compact_exponent() {
        let fixture = plural_fixture();
        let format = compact_format(options_with(|options| {
            options.notation = Some(Notation::Compact);
        }));
        let result = format
            .resolve_plural(NumberInput::Number(1000.0), PluralType::Cardinal, &fixture)
            .unwrap();
        assert_eq!(result.formatted, "1");
        let operands = result.operands.unwrap();
        assert_eq!(operands.n, "1");
        assert_eq!(operands.c, 3);
        assert_eq!(result.category, PluralCategory::Many);
    }

    #[test]
    fn plural_fixture_validation_rejects_bad_records() {
        let mut duplicate = plural_fixture();
        duplicate.records[1] = duplicate.records[0].clone();
        assert!(matches!(
            duplicate.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        let too_many = PluralFixture {
            records: (0..=MAX_PLURAL_RECORDS)
                .map(|index| PluralRuleRecord {
                    plural_type: PluralType::Cardinal,
                    n: index.to_string(),
                    c: 0,
                    category: PluralCategory::Other,
                })
                .collect(),
            default: PluralCategory::Other,
        };
        assert!(matches!(
            too_many.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));
    }

    fn plural_rules() -> PluralRules {
        PluralRules {
            cardinal: plural_fixture(),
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
    fn plural_rules_select_cardinal_and_ordinal() {
        let rules = plural_rules();
        rules.validate().unwrap();
        let format = NumberFormat::new(NumberFormatOptions::default()).unwrap();

        assert_eq!(
            format
                .resolve_plural(
                    NumberInput::Number(1.0),
                    PluralType::Cardinal,
                    rules.fixture(PluralType::Cardinal)
                )
                .unwrap()
                .category,
            PluralCategory::One
        );
        assert_eq!(
            format
                .resolve_plural(
                    NumberInput::Number(1.0),
                    PluralType::Ordinal,
                    rules.fixture(PluralType::Ordinal)
                )
                .unwrap()
                .category,
            PluralCategory::Two
        );

        let operands = PluralOperands::from_decimal_string("1", 0).unwrap();
        assert_eq!(
            rules.select(PluralType::Cardinal, &operands),
            PluralCategory::One
        );
        assert_eq!(
            rules.select(PluralType::Ordinal, &operands),
            PluralCategory::Two
        );
    }

    #[test]
    fn plural_ranges_use_explicit_records_and_equality() {
        let rules = plural_rules();
        let format = NumberFormat::new(NumberFormatOptions::default()).unwrap();
        let range = format
            .resolve_plural_range(
                NumberInput::Number(1.0),
                NumberInput::Number(2.0),
                PluralType::Cardinal,
                &rules,
            )
            .unwrap();
        assert_eq!(range.start.category, PluralCategory::One);
        assert_eq!(range.end.category, PluralCategory::Other);
        assert_eq!(range.category, PluralCategory::Few);

        let rounded = NumberFormat::new(options_with(|options| {
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
        }))
        .unwrap();
        let equal = rounded
            .resolve_plural_range(
                NumberInput::Number(1.001),
                NumberInput::Number(1.002),
                PluralType::Cardinal,
                &rules,
            )
            .unwrap();
        assert_eq!(equal.start.formatted, equal.end.formatted);
        assert_eq!(equal.category, PluralCategory::One);

        assert!(matches!(
            format.resolve_plural_range(
                NumberInput::Number(f64::NAN),
                NumberInput::Number(1.0),
                PluralType::Cardinal,
                &rules,
            ),
            Err(NumberFormatError::Range(_))
        ));
    }

    #[test]
    fn plural_rules_validate_ranges_and_keep_large_decimals_exact() {
        let mut rules = plural_rules();
        rules.ranges.push(rules.ranges[0].clone());
        assert!(matches!(
            rules.validate(),
            Err(NumberFormatError::InvalidInput(_))
        ));

        let format = NumberFormat::new(NumberFormatOptions::default()).unwrap();
        let huge = format
            .resolve_plural(
                NumberInput::BigIntDecimal("1234567890123456789012345678901234567890"),
                PluralType::Cardinal,
                &plural_rules().cardinal,
            )
            .unwrap();
        let operands = huge.operands.unwrap();
        assert_eq!(operands.i, "1234567890123456789012345678901234567890");
        assert_eq!(operands.v, 0);

        let exact_format = NumberFormat::new(options_with(|options| {
            options.maximum_fraction_digits = Some(20);
        }))
        .unwrap();
        let exact = exact_format
            .resolve_plural(
                NumberInput::ExactDecimal {
                    negative: false,
                    digits: "123456789012345678901234567890",
                    exponent: -10,
                },
                PluralType::Cardinal,
                &plural_rules().cardinal,
            )
            .unwrap();
        let operands = exact.operands.unwrap();
        assert_eq!(operands.n, "12345678901234567890.123456789");
        assert_eq!(operands.v, 9);
    }

    #[test]
    fn structured_parts_cover_decimal_grouping_and_percent() {
        let format = NumberFormat::new(NumberFormatOptions::default()).unwrap();
        let parts = format.format_to_parts(NumberInput::Number(1234.5)).unwrap();
        assert_eq!(
            parts,
            vec![
                Part {
                    kind: PartType::Integer,
                    value: String::from("1")
                },
                Part {
                    kind: PartType::Group,
                    value: String::from(",")
                },
                Part {
                    kind: PartType::Integer,
                    value: String::from("234")
                },
                Part {
                    kind: PartType::Decimal,
                    value: String::from(".")
                },
                Part {
                    kind: PartType::Fraction,
                    value: String::from("5")
                },
            ]
        );

        let percent = NumberFormat::new(options_with(|options| {
            options.style = Some(Style::Percent);
        }))
        .unwrap();
        let parts = percent.format_to_parts(NumberInput::Number(0.55)).unwrap();
        assert_eq!(parts.last().unwrap().kind, PartType::PercentSign);
        assert_eq!(parts.last().unwrap().value, "%");
    }

    #[test]
    fn bigint_and_exact_decimal_inputs_group_correctly() {
        let format = NumberFormat::new(NumberFormatOptions::default()).unwrap();
        assert_eq!(
            format
                .format(NumberInput::BigIntDecimal("1234567890123"))
                .unwrap(),
            "1,234,567,890,123"
        );
        assert_eq!(
            format
                .format(NumberInput::ExactDecimal {
                    negative: false,
                    digits: "12345",
                    exponent: -3,
                })
                .unwrap(),
            "12.345"
        );
        assert_eq!(
            format
                .format(NumberInput::BigIntDecimal(
                    "-1234567890123456789012345678901234567890"
                ))
                .unwrap(),
            "-1,234,567,890,123,456,789,012,345,678,901,234,567,890"
        );
    }

    #[test]
    fn scientific_and_engineering_notation() {
        let scientific = options_with(|options| options.notation = Some(Notation::Scientific));
        let engineering = options_with(|options| options.notation = Some(Notation::Engineering));

        assert_eq!(format_number(987_654_321.0, scientific.clone()), "9.877E8");
        assert_eq!(
            format_number(987_654_321.0, engineering.clone()),
            "987.654E6"
        );
        assert_eq!(
            format_number(
                12_345.0,
                options_with(|options| {
                    options.notation = Some(Notation::Scientific);
                    options.minimum_fraction_digits = Some(2);
                    options.maximum_fraction_digits = Some(2);
                })
            ),
            "1.23E4"
        );
        assert_eq!(format_number(0.000123, scientific.clone()), "1.23E-4");
        assert_eq!(format_number(0.000123, engineering.clone()), "123E-6");
        assert_eq!(format_number(0.0, scientific.clone()), "0E0");
        assert_eq!(format_number(-0.0, scientific.clone()), "-0E0");

        // Rounding across a power of ten must update the exponent.
        let carry = options_with(|options| {
            options.notation = Some(Notation::Scientific);
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
        });
        assert_eq!(format_number(999_999.0, carry.clone()), "1.00E6");
        let engineering_carry = options_with(|options| {
            options.notation = Some(Notation::Engineering);
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
        });
        assert_eq!(format_number(999_999.0, engineering_carry), "1.00E6");

        // Percent scales before the exponent is computed; percent defaults to
        // zero fraction digits, so the coefficient rounds to six.
        assert_eq!(
            format_number(
                0.55,
                options_with(|options| {
                    options.style = Some(Style::Percent);
                    options.notation = Some(Notation::Scientific);
                })
            ),
            "6E1%"
        );
        assert_eq!(
            format_number(
                0.55,
                options_with(|options| {
                    options.style = Some(Style::Percent);
                    options.notation = Some(Notation::Scientific);
                    options.minimum_fraction_digits = Some(1);
                })
            ),
            "5.5E1%"
        );
    }

    #[test]
    fn scientific_parts_include_exponent_entries() {
        let format = NumberFormat::new(options_with(|options| {
            options.notation = Some(Notation::Scientific);
        }))
        .unwrap();
        let parts = format
            .format_to_parts(NumberInput::Number(987_654_321.0))
            .unwrap();
        assert_eq!(
            parts,
            vec![
                Part {
                    kind: PartType::Integer,
                    value: String::from("9")
                },
                Part {
                    kind: PartType::Decimal,
                    value: String::from(".")
                },
                Part {
                    kind: PartType::Fraction,
                    value: String::from("877")
                },
                Part {
                    kind: PartType::ExponentSeparator,
                    value: String::from("E")
                },
                Part {
                    kind: PartType::ExponentInteger,
                    value: String::from("8")
                },
            ]
        );

        let negative = NumberFormat::new(options_with(|options| {
            options.notation = Some(Notation::Scientific);
        }))
        .unwrap();
        let parts = negative
            .format_to_parts(NumberInput::Number(0.000123))
            .unwrap();
        assert!(
            parts
                .iter()
                .any(|part| part.kind == PartType::ExponentMinusSign)
        );
    }

    #[test]
    fn scientific_carry_with_significant_digits() {
        assert_eq!(
            format_number(
                9.999,
                options_with(|options| {
                    options.notation = Some(Notation::Scientific);
                    options.minimum_significant_digits = Some(3);
                    options.maximum_significant_digits = Some(3);
                })
            ),
            "1.00E1"
        );
        assert_eq!(
            format_number(
                9_999.0,
                options_with(|options| {
                    options.notation = Some(Notation::Engineering);
                    options.minimum_significant_digits = Some(3);
                    options.maximum_significant_digits = Some(3);
                })
            ),
            "10.0E3"
        );
        assert_eq!(
            format_number(
                9_999.0,
                options_with(|options| {
                    options.minimum_significant_digits = Some(3);
                    options.maximum_significant_digits = Some(3);
                })
            ),
            "10,000"
        );
    }

    #[test]
    fn notation_thresholds_and_special_values() {
        let scientific = options_with(|options| options.notation = Some(Notation::Scientific));
        assert_eq!(format_number(1000.0, scientific.clone()), "1E3");
        assert_eq!(format_number(1e-7, scientific), "1E-7");
        assert_eq!(
            format_number(
                -0.0001,
                options_with(|options| options.maximum_fraction_digits = Some(2))
            ),
            "-0"
        );
        assert_eq!(
            format_number(
                f64::INFINITY,
                options_with(|options| options.style = Some(Style::Percent))
            ),
            "\u{221e}%"
        );
        let resolved = NumberFormat::new(options_with(|options| {
            options.minimum_significant_digits = Some(2);
            options.maximum_significant_digits = Some(6);
        }))
        .unwrap()
        .resolved()
        .clone();
        assert_eq!(resolved.minimum_significant_digits, 2);
        assert_eq!(resolved.maximum_significant_digits, 6);
        assert_eq!(resolved.rounding_type, RoundingType::SignificantDigits);
    }

    #[test]
    fn bounded_option_value_matrix_keeps_parts_consistent() {
        let values = [
            0.0,
            -0.0,
            1.25,
            -1234.5,
            1e-7,
            1e21,
            f64::NAN,
            f64::INFINITY,
        ];
        let notations = [
            Notation::Standard,
            Notation::Scientific,
            Notation::Engineering,
        ];
        let styles = [Style::Decimal, Style::Percent];
        let signs = [
            SignDisplay::Auto,
            SignDisplay::Always,
            SignDisplay::ExceptZero,
            SignDisplay::Negative,
        ];
        let mut checked = 0;
        for value in values {
            for notation in notations {
                for style in styles {
                    for sign_display in signs {
                        let options = options_with(|options| {
                            options.notation = Some(notation);
                            options.style = Some(style);
                            options.sign_display = Some(sign_display);
                        });
                        let format = NumberFormat::new(options).unwrap();
                        let text = format.format(NumberInput::Number(value)).unwrap();
                        let joined: String = format
                            .format_to_parts(NumberInput::Number(value))
                            .unwrap()
                            .into_iter()
                            .map(|part| part.value)
                            .collect();
                        assert_eq!(text, joined, "{value} {notation:?} {style:?}");
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(
            checked,
            values.len() * notations.len() * styles.len() * signs.len()
        );
    }

    #[test]
    fn range_formatting_and_source_attribution() {
        let format = NumberFormat::new(NumberFormatOptions::default()).unwrap();
        assert_eq!(
            format
                .format_range(NumberInput::Number(1.0), NumberInput::Number(3.0))
                .unwrap(),
            "1\u{2013}3"
        );
        let parts = format
            .format_range_to_parts(NumberInput::Number(1000.0), NumberInput::Number(2000.0))
            .unwrap();
        assert!(
            parts
                .iter()
                .any(|part| part.source == RangeSource::StartRange)
        );
        assert!(
            parts
                .iter()
                .any(|part| part.source == RangeSource::EndRange)
        );
        assert!(parts.iter().any(|part| {
            part.source == RangeSource::Shared && part.part.kind == PartType::Literal
        }));
        assert!(parts.iter().any(|part| part.part.kind == PartType::Group));
        let joined: String = parts.iter().map(|part| part.part.value.as_str()).collect();
        assert_eq!(joined, "1,000\u{2013}2,000");
    }

    #[test]
    fn equal_ranges_after_rounding_are_approximate_and_shared() {
        let format = NumberFormat::new(options_with(|options| {
            options.minimum_fraction_digits = Some(2);
            options.maximum_fraction_digits = Some(2);
        }))
        .unwrap();
        let parts = format
            .format_range_to_parts(NumberInput::Number(1.001), NumberInput::Number(1.002))
            .unwrap();
        assert_eq!(
            parts.first().unwrap().part.kind,
            PartType::ApproximatelySign
        );
        assert!(parts.iter().all(|part| part.source == RangeSource::Shared));
        let joined: String = parts.iter().map(|part| part.part.value.as_str()).collect();
        assert_eq!(joined, "~1.00");
    }

    #[test]
    fn range_negative_zero_nan_and_infinity() {
        let format = NumberFormat::new(NumberFormatOptions::default()).unwrap();
        assert_eq!(
            format
                .format_range(NumberInput::Number(-0.0), NumberInput::Number(0.0))
                .unwrap(),
            "-0\u{2013}0"
        );

        let no_sign = NumberFormat::new(options_with(|options| {
            options.sign_display = Some(SignDisplay::Never);
        }))
        .unwrap();
        assert_eq!(
            no_sign
                .format_range(NumberInput::Number(-0.0), NumberInput::Number(0.0))
                .unwrap(),
            "~0"
        );

        assert!(matches!(
            format.format_range(NumberInput::Number(f64::NAN), NumberInput::Number(1.0)),
            Err(NumberFormatError::Range(_))
        ));
        assert_eq!(
            format
                .format_range(
                    NumberInput::Number(f64::INFINITY),
                    NumberInput::Number(f64::INFINITY)
                )
                .unwrap(),
            "~\u{221e}"
        );
        assert_eq!(
            format
                .format_range(NumberInput::Number(1.0), NumberInput::Number(f64::INFINITY))
                .unwrap(),
            "1\u{2013}\u{221e}"
        );
    }

    #[test]
    fn range_keeps_percent_and_sign_parts() {
        let format = NumberFormat::new(options_with(|options| {
            options.style = Some(Style::Percent);
            options.sign_display = Some(SignDisplay::ExceptZero);
        }))
        .unwrap();
        let parts = format
            .format_range_to_parts(NumberInput::Number(0.1), NumberInput::Number(0.2))
            .unwrap();
        let joined: String = parts.iter().map(|part| part.part.value.as_str()).collect();
        assert_eq!(joined, "+10%\u{2013}+20%");
        assert!(
            parts
                .iter()
                .any(|part| part.part.kind == PartType::PlusSign)
        );
        assert!(
            parts
                .iter()
                .any(|part| part.part.kind == PartType::PercentSign)
        );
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

        let long_digits = "1".repeat(MAX_INPUT_DIGITS + 1);
        assert!(matches!(
            DecimalQuantity::from_input(NumberInput::ExactDecimal {
                negative: false,
                digits: &long_digits,
                exponent: 0,
            }),
            Err(NumberFormatError::InvalidInput(_))
        ));
    }
}
