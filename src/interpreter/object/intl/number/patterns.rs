// SPDX-License-Identifier: BSD-3-Clause
//! Typed affixes from number_patterns.js. Only the immutable generated data is
//! process-wide. Formatter state and the bound callable belong to the realm.

use super::*;

type Key = (&'static str, &'static str);
static RECORDS: LazyLock<HashMap<Key, &'static str>> = LazyLock::new(|| {
    include_str!("../number_patterns.tsv")
        .lines()
        .map(|line| {
            let (locale, record) = line.split_once('\t').unwrap();
            let (key, value) = record.split_once('\t').unwrap();
            ((locale, key), value)
        })
        .collect()
});

pub(super) fn resolve(
    options: &NumberFormatOptions,
) -> Result<ResolvedNumberFormat, NumberFormatError> {
    let currency = options.currency.as_ref().map(|s| s.to_ascii_uppercase());
    let digits = currency
        .as_deref()
        .and_then(|code| RECORDS.get(&("*", code)))
        .map_or(2, |d| d.parse().unwrap());
    resolve_digits(options, digits, currency, options.unit.clone())
}

#[cfg(not(feature = "system-icu"))]
pub(super) struct Patterns {
    style: Option<std::borrow::Cow<'static, str>>,
    currency: Option<CurrencyLayout>,
    scales: Vec<(i32, &'static str)>,
    plural: &'static str,
}

#[cfg(not(feature = "system-icu"))]
struct CurrencyLayout {
    label: String,
    layouts: &'static str,
    accounting: bool,
    grouping: (usize, bool),
    group: String,
    decimal: String,
}

#[cfg(not(feature = "system-icu"))]
impl CurrencyLayout {
    fn apply(
        &self,
        pattern: PatternKind,
        finite: bool,
        parts: Vec<Part>,
        symbols: &NumberSymbols,
    ) -> Vec<Part> {
        // See currencyPattern in number_patterns.js for the ordering.
        let index = 6 * usize::from(self.accounting)
            + 3 * usize::from(!finite)
            + match pattern {
                PatternKind::Zero => 0,
                PatternKind::Negative => 1,
                PatternKind::Positive => 2,
            };
        let layout = self.layouts.split(';').nth(index).unwrap();
        apply(layout, b'x', false, Some((&self.label, symbols)), parts)
    }
}

#[cfg(not(feature = "system-icu"))]
impl Patterns {
    pub(super) fn new(locale: &str, r: &ResolvedNumberFormat) -> Result<Self, NumberFormatError> {
        let language = locale.split('-').next().unwrap();
        let get = |key: &str| {
            RECORDS
                .get(&(locale, key))
                .or_else(|| RECORDS.get(&(language, key)))
                .copied()
        };
        let mut currency = None;
        let style = if let Some(code) = &r.currency {
            let (prefix, id) = match r.currency_display {
                CurrencyDisplay::Code => ("s", "ZZZ"),
                CurrencyDisplay::Symbol => ("s", code.as_str()),
                CurrencyDisplay::NarrowSymbol => ("n", code.as_str()),
                CurrencyDisplay::Name => ("a", code.as_str()),
                CurrencyDisplay::FormalSymbol | CurrencyDisplay::Never => {
                    unreachable!("disabled currency displays")
                }
            };
            let record = get(&format!("{prefix}/{id}"))
                .unwrap_or_else(|| get(&format!("{prefix}/ZZZ")).unwrap());
            let accounting = r.currency_sign == CurrencySign::Accounting
                && r.currency_display != CurrencyDisplay::Name;
            let mut fields = get(if accounting { "accounting" } else { "standard" })
                .unwrap()
                .split('|');
            let grouping = (
                fields.next().unwrap().parse().unwrap(),
                fields.next() == Some("0"),
            );
            let group = unescape(fields.next().unwrap());
            let decimal = unescape(fields.next().unwrap());
            let (layouts, label) = if r.currency_display == CurrencyDisplay::Name {
                ("", code.clone())
            } else {
                let (id, label) = record.split_once('|').unwrap();
                (
                    RECORDS[&("*", id)],
                    if label == "@" {
                        code.clone()
                    } else {
                        unescape(label)
                    },
                )
            };
            currency = Some(CurrencyLayout {
                layouts,
                label,
                accounting,
                grouping,
                group,
                decimal,
            });
            (r.currency_display == CurrencyDisplay::Name)
                .then_some(std::borrow::Cow::Borrowed(record))
        } else if let Some(unit) = &r.unit {
            let display = unit_display(r.unit_display);
            Some(if unit.contains("-per-") {
                std::borrow::Cow::Owned(compound::pattern(locale, display, unit).ok_or(
                    NumberFormatError::Unsupported("compound unit pattern unavailable"),
                )?)
            } else {
                std::borrow::Cow::Borrowed(
                    get(&format!("{display}/{unit}"))
                        .ok_or(NumberFormatError::Unsupported("unit pattern unavailable"))?,
                )
            })
        } else {
            None
        };
        let mut scales = Vec::new();
        if r.notation == Notation::Compact {
            let display = compact_display(r.compact_display);
            for power in get(display).unwrap().split(',') {
                scales.push((
                    power.parse().unwrap(),
                    get(&format!("{display}/{power}")).unwrap(),
                ));
            }
        }
        Ok(Self {
            style,
            scales,
            plural: get("plural").unwrap(),
            currency,
        })
    }

    fn scale(&self, magnitude: i32) -> i32 {
        self.scales
            .iter()
            .rev()
            .find(|(power, _)| *power <= magnitude)
            .map_or(0, |(power, _)| *power)
    }

    // For the snapshot languages the integer categories repeat in blocks
    // of 100 after the small integers. Separate tables cover visible zeros
    // and nonzero fractions. Never convert a large coefficient to f64.
    fn category(&self, coefficient: Option<&str>) -> Result<u8, Error> {
        category_for(self.plural, coefficient)
    }
}

fn category_for(plural: &str, coefficient: Option<&str>) -> Result<u8, Error> {
    let Some(text) = coefficient else {
        return Ok(b'x');
    };
    let (integer, fraction) = text.split_once('.').unwrap_or((text, ""));
    let integer = integer.trim_start_matches('0');
    // Only the final two decimal digits are needed for the repeating
    // portion. A malformed coefficient must not panic in a host call.
    let tail = integer.as_bytes();
    let mut index = if tail.len() > 2 { 100 } else { 0 };
    let mut place = 1;
    for &digit in tail.iter().rev().take(2) {
        if !digit.is_ascii_digit() {
            return Err(Error::Heap);
        }
        index += usize::from(digit - b'0') * place;
        place *= 10;
    }
    let table = if fraction.is_empty() {
        0
    } else if fraction.bytes().all(|d| d == b'0') {
        1
    } else {
        2
    };
    plural
        .as_bytes()
        .get(table * 201 + index)
        .copied()
        .ok_or(Error::Heap)
}

pub(super) fn unit_display(display: UnitDisplay) -> &'static str {
    match display {
        UnitDisplay::Short => "short",
        UnitDisplay::Long => "long",
        UnitDisplay::Narrow => "narrow",
    }
}

pub(super) fn compact_display(display: CompactDisplay) -> &'static str {
    match display {
        CompactDisplay::Short => "short",
        CompactDisplay::Long => "long",
    }
}

fn unescape(text: &str) -> String {
    let mut chunks = text.split('\\');
    let mut result = chunks.next().unwrap().to_owned();
    for chunk in chunks {
        let (hex, rest) = chunk.split_at(4);
        result.push(char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap());
        result.push_str(rest);
    }
    result
}

fn apply(
    pattern: &str,
    category: u8,
    exact_one: bool,
    currency: Option<(&str, &NumberSymbols)>,
    mut number: Vec<Part>,
) -> Vec<Part> {
    let mut choices = pattern.split(';');
    let mut selected = choices.next().unwrap();
    for choice in choices {
        let (key, form) = choice.split_at(1);
        if key == "1" && exact_one {
            selected = form;
            break;
        }
        if key.as_bytes()[0] == category {
            selected = form
        }
    }
    let mut result = Vec::new();
    for token in selected.split('|') {
        let (key, value) = token.split_at(1);
        match key {
            "#" => result.append(&mut number),
            "@" => result.push(Part {
                kind: PartType::Currency,
                value: currency.unwrap().0.to_owned(),
            }),
            "+" | "-" => {
                let symbols = currency.unwrap().1;
                let (kind, value) = if key == "+" {
                    (PartType::PlusSign, &symbols.plus_sign)
                } else {
                    (PartType::MinusSign, &symbols.minus_sign)
                };
                result.push(Part {
                    kind,
                    value: value.clone(),
                });
            }
            _ => {
                let kind = match key {
                    "l" => PartType::Literal,
                    "c" => PartType::Currency,
                    "u" => PartType::Unit,
                    "k" => PartType::Compact,
                    _ => unreachable!("invalid number_patterns.tsv token"),
                };
                result.push(Part {
                    kind,
                    value: unescape(value),
                });
            }
        }
    }
    result
}

/// Apply a DurationFormat CLDR unit pattern without adding any duration-only
/// locale records to the global NumberFormat inventory.
pub(in crate::interpreter::object::intl) fn duration_unit(
    plural: &'static str,
    pattern: &str,
    coefficient: Option<&str>,
    parts: Vec<Part>,
) -> Result<Vec<Part>, Error> {
    Ok(apply(
        pattern,
        category_for(plural, coefficient)?,
        false,
        None,
        parts,
    ))
}

#[cfg(not(feature = "system-icu"))]
fn literal(out: &mut Vec<Part>, text: &str) {
    if !text.is_empty() {
        out.push(Part {
            kind: PartType::Literal,
            value: text.to_owned(),
        })
    }
}

#[cfg(not(feature = "system-icu"))]
impl Formatter {
    // Use the same rounded coefficient for plural selection and rendering.
    pub(in crate::interpreter::object::intl) fn relative_parts(
        &self,
        magnitude: f64,
    ) -> Result<(u8, Vec<Part>), Error> {
        let numeric = self
            .resolved
            .numeric_parts(
                NumberInput::Number(magnitude),
                &self.data.symbols,
                self.data.decimal_grouping,
                |_| 0,
            )
            .map_err(|_| Error::StringLimit)?;
        Ok((
            self.patterns.category(numeric.coefficient.as_deref())?,
            numeric.parts,
        ))
    }

    pub(super) fn partition(&self, input: NumberInput<'_>) -> Result<Vec<Part>, Error> {
        let r = &self.resolved;
        let symbols = &self.data.symbols;
        let grouping = if let Some(currency) = &self.patterns.currency {
            currency.grouping
        } else if r.style == Style::Percent {
            self.data.percent_grouping
        } else {
            self.data.decimal_grouping
        };
        let numeric = r
            .numeric_parts(input, symbols, grouping, |m| self.patterns.scale(m))
            .map_err(|_| Error::StringLimit)?;
        let coefficient = numeric.coefficient.as_deref();
        let category = self.patterns.category(coefficient)?;
        let mut parts = Vec::new();
        for mut part in numeric.parts {
            if let Some(currency) = &self.patterns.currency
                && self.data.system == self.default_system
            {
                match part.kind {
                    PartType::Group => part.value.clone_from(&currency.group),
                    PartType::Decimal => part.value.clone_from(&currency.decimal),
                    _ => {}
                }
            }
            if part.kind == PartType::ExponentMinusSign {
                literal(&mut parts, &self.data.exponent[0]);
                parts.push(part);
                literal(&mut parts, &self.data.exponent[1]);
            } else {
                parts.push(part)
            }
        }
        if r.notation == Notation::Compact && numeric.exponent != 0 {
            let (_, pattern) = self
                .patterns
                .scales
                .iter()
                .find(|(power, _)| *power == numeric.exponent)
                .unwrap();
            let wide = coefficient.is_some_and(|text| {
                text.split('.')
                    .next()
                    .unwrap()
                    .trim_start_matches('0')
                    .len()
                    > 1
            });
            let pattern = pattern
                .split_once('~')
                .map_or(*pattern, |(small, large)| if wide { large } else { small });
            parts = apply(pattern, category, coefficient == Some("1"), None, parts);
        }
        if r.style == Style::Percent {
            literal(&mut parts, &self.data.percent[0]);
            parts.push(Part {
                kind: PartType::PercentSign,
                value: symbols.percent_sign.clone(),
            });
            literal(&mut parts, &self.data.percent[1]);
        }
        if let Some(currency) = &self.patterns.currency {
            if let Some(name) = self.patterns.style.as_deref() {
                parts = apply(
                    name,
                    category,
                    false,
                    Some((&currency.label, symbols)),
                    parts,
                );
            } else {
                return Ok(currency.apply(numeric.pattern, coefficient.is_some(), parts, symbols));
            }
        }
        let mut result = Vec::new();
        if numeric.pattern != PatternKind::Zero {
            let (kind, sign, affix) = if numeric.pattern == PatternKind::Negative {
                (PartType::MinusSign, &symbols.minus_sign, &self.data.minus)
            } else {
                (PartType::PlusSign, &symbols.plus_sign, &self.data.plus)
            };
            literal(&mut result, &affix[0]);
            result.push(Part {
                kind,
                value: sign.clone(),
            });
            literal(&mut result, &affix[1]);
        }
        result.extend(parts);
        // A unit pattern can surround the entire signed number (e.g. Korean).
        if r.unit.is_some() {
            result = apply(
                self.patterns.style.as_deref().unwrap(),
                category,
                false,
                None,
                result,
            );
        }
        Ok(result)
    }
}

#[cfg(not(feature = "system-icu"))]
impl Formatter {
    pub(in crate::interpreter::object::intl) fn plural_coefficient(
        &self,
        value: &R,
    ) -> Result<(Option<String>, i32), Error> {
        let numeric = self.with_input(value, |input| {
            self.resolved
                .numeric_parts(input, &self.data.symbols, self.data.decimal_grouping, |m| {
                    self.patterns.scale(m)
                })
                .map_err(|_| Error::StringLimit)
        })?;
        Ok((numeric.coefficient, numeric.exponent))
    }
}
