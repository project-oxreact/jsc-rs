// SPDX-License-Identifier: BSD-3-Clause
//! ICU number skeletons built exclusively from validated ECMA-402 options.
use crate::intl_number_format::*;

pub(super) fn digits(r: &ResolvedNumberFormat) -> String {
    let mode = match r.rounding_mode {
        RoundingMode::Ceil => "ceiling",
        RoundingMode::Floor => "floor",
        RoundingMode::Expand => "up",
        RoundingMode::Trunc => "down",
        RoundingMode::HalfCeil => "half-ceiling",
        RoundingMode::HalfFloor => "half-floor",
        RoundingMode::HalfExpand => "half-up",
        RoundingMode::HalfTrunc => "half-down",
        RoundingMode::HalfEven => "half-even",
    };
    let mut s = format!(
        "rounding-mode-{mode} integer-width/*{} ",
        "0".repeat(r.minimum_integer_digits.into())
    );
    if r.rounding_increment != 1 {
        let width = usize::from(r.maximum_fraction_digits);
        let mut increment = format!("{:0size$}", r.rounding_increment, size = width + 1);
        increment.insert(increment.len() - width, '.');
        s.push_str("precision-increment/");
        s.push_str(&increment);
    } else {
        let mut precision = |c, min: u8, max: u8| {
            s.extend(std::iter::repeat_n(c, usize::from(min)));
            s.extend(std::iter::repeat_n('#', usize::from(max - min)));
        };
        match r.rounding_type {
            RoundingType::SignificantDigits => precision(
                '@',
                r.minimum_significant_digits,
                r.maximum_significant_digits,
            ),
            rounding => {
                s.push('.');
                s.push_str(&"0".repeat(r.minimum_fraction_digits.into()));
                s.push_str(
                    &"#".repeat((r.maximum_fraction_digits - r.minimum_fraction_digits).into()),
                );
                if rounding != RoundingType::FractionDigits {
                    s.push('/');
                    s.push_str(&"@".repeat(r.minimum_significant_digits.into()));
                    s.push_str(&"#".repeat(
                        (r.maximum_significant_digits - r.minimum_significant_digits).into(),
                    ));
                    s.push(if rounding == RoundingType::MorePrecision {
                        'r'
                    } else {
                        's'
                    });
                }
            }
        }
    }
    if r.trailing_zero_display == TrailingZeroDisplay::StripIfInteger {
        s.push_str("/w")
    }
    s.push_str(match r.notation {
        Notation::Standard => "",
        Notation::Engineering => " engineering",
        Notation::Scientific => " scientific",
        Notation::Compact if r.compact_display == CompactDisplay::Long => " compact-long",
        Notation::Compact => " compact-short",
    });
    s
}
pub(super) fn number(r: &ResolvedNumberFormat) -> String {
    let mut s = digits(r);
    match r.style {
        Style::Decimal => {}
        Style::Percent => s.push_str(" percent scale/100"),
        Style::Currency => {
            s.push_str(" currency/");
            s.push_str(r.currency.as_deref().unwrap());
            s.push_str(match r.currency_display {
                CurrencyDisplay::Code => " unit-width-iso-code",
                CurrencyDisplay::Name => " unit-width-full-name",
                CurrencyDisplay::FormalSymbol => " unit-width-formal",
                CurrencyDisplay::NarrowSymbol => " unit-width-narrow",
                CurrencyDisplay::Never => " unit-width-hidden",
                CurrencyDisplay::Symbol => "",
            });
        }
        Style::Unit => {
            s.push_str(" unit/");
            s.push_str(r.unit.as_deref().unwrap());
            s.push_str(match r.unit_display {
                UnitDisplay::Short => " unit-width-short",
                UnitDisplay::Long => " unit-width-full-name",
                UnitDisplay::Narrow => " unit-width-narrow",
            });
        }
    }
    let accounting = r.style == Style::Currency && r.currency_sign == CurrencySign::Accounting;
    s.push_str(match (r.sign_display, accounting) {
        (SignDisplay::Never, _) => " sign-never",
        (SignDisplay::Always, true) => " sign-accounting-always",
        (SignDisplay::Always, false) => " sign-always",
        (SignDisplay::ExceptZero, true) => " sign-accounting-except-zero",
        (SignDisplay::ExceptZero, false) => " sign-except-zero",
        (SignDisplay::Negative, true) => " sign-accounting-negative",
        (SignDisplay::Negative, false) => " sign-negative",
        (SignDisplay::Auto, true) => " sign-accounting",
        (SignDisplay::Auto, false) => " sign-auto",
    });
    s.push_str(match r.use_grouping {
        UseGrouping::False => " group-off",
        UseGrouping::Min2 => " group-min2",
        UseGrouping::Always => " group-on-aligned",
        UseGrouping::Auto => " group-auto",
    });
    s
}
