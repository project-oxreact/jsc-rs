// SPDX-License-Identifier: BSD-3-Clause
//! PartitionDurationFormatPattern. Preserve an exact integer coefficient
//! when combining subsecond fields, including values above 2^53.
use super::*;
use crate::intl_number_format::{
    NumberFormatOptions, NumberInput, Part, PartType, ResolvedNumberFormat, RoundingMode,
    UseGrouping, resolve_options,
};
use crate::temporal::Duration;

pub(super) struct Field {
    pub kind: &'static str,
    pub value: String,
    pub unit: Option<&'static str>,
}

impl Field {
    fn literal(text: &str) -> Self {
        Self {
            kind: "literal",
            value: text.to_owned(),
            unit: None,
        }
    }
}

impl Formatter {
    fn number(&self, i: usize, scale: usize) -> Result<&ResolvedNumberFormat, Error> {
        let unit = &self.units[i];
        if let Some(f) = unit.number.get() {
            return Ok(f);
        }
        let mut options = NumberFormatOptions::default();
        if numeric(&unit.style) || self.data.primary != 3 || self.data.symbols.group.is_empty() {
            options.use_grouping = Some(UseGrouping::False);
        }
        if unit.style == "2-digit" {
            options.minimum_integer_digits = Some(2)
        }
        if scale != 0 {
            options.rounding_mode = Some(RoundingMode::Trunc);
            options.minimum_fraction_digits = Some(self.digits.unwrap_or(0));
            options.maximum_fraction_digits = Some(self.digits.unwrap_or(9));
        }
        let f = resolve_options(&options).map_err(|_| Error::Heap)?;
        Ok(unit.number.get_or_init(|| f))
    }

    pub(super) fn partition(&self, d: Duration) -> Result<Vec<Field>, Error> {
        let mut values = [
            i128::from(d.years),
            d.months.into(),
            d.weeks.into(),
            d.days.into(),
            d.hours.into(),
            d.minutes.into(),
            d.seconds.into(),
            d.milliseconds.into(),
            d.microseconds,
            d.nanoseconds,
        ];
        let negative = values.iter().any(|v| *v < 0);
        let last = (6..9)
            .find(|&i| self.units[i + 1].style == "numeric")
            .unwrap_or(9);
        // Temporal's validated duration bounds fit the whole sum in i128.
        for i in last + 1..10 {
            values[last] = values[last] * 1000 + values[i]
        }
        let shown = |i: usize| values[i] != 0 || self.units[i].display == "always";
        let mut groups: Vec<Vec<Field>> = Vec::new();
        let mut clock = false;
        for (i, &value) in values.iter().enumerate().take(last + 1) {
            let digital = numeric(&self.units[i].style);
            if !(shown(i) || (digital && i == 5 && shown(4) && shown(6))) {
                continue;
            }
            let scale = if i == last { 3 * (9 - last) } else { 0 };
            let digits = value.unsigned_abs().to_string();
            let input = NumberInput::ExactDecimal {
                negative: false,
                digits: &digits,
                exponent: -(scale as i32),
            };
            let numeric = self
                .number(i, scale)?
                .numeric_parts(input, &self.data.symbols, self.data.grouping, |_| 0)
                .map_err(|_| Error::StringLimit)?;
            let mut parts = Vec::new();
            // The first visible field carries the sign even if its magnitude
            // is zero. Affixes belong inside the locale's unit pattern.
            if negative && groups.is_empty() {
                let [before, after] = &self.data.minus;
                if !before.is_empty() {
                    parts.push(Part {
                        kind: PartType::Literal,
                        value: before.clone(),
                    })
                }
                parts.push(Part {
                    kind: PartType::MinusSign,
                    value: self.data.symbols.minus_sign.clone(),
                });
                if !after.is_empty() {
                    parts.push(Part {
                        kind: PartType::Literal,
                        value: after.clone(),
                    })
                }
            } else if !self.data.unsigned_prefix.is_empty() {
                parts.push(Part {
                    kind: PartType::Literal,
                    value: self.data.unsigned_prefix.clone(),
                });
            }
            // The shared decimal renderer assumes a three-digit final group.
            // For other widths, split the ungrouped localized integer by digit.
            for part in numeric.parts {
                if digital
                    || self.data.primary == 3
                    || self.data.symbols.group.is_empty()
                    || part.kind != PartType::Integer
                {
                    parts.push(part);
                    continue;
                }
                let mut remaining = part.value.chars().count();
                let mut start = 0;
                for (offset, _) in part.value.char_indices() {
                    if offset > 0
                        && remaining >= self.data.primary
                        && (remaining - self.data.primary).is_multiple_of(self.data.grouping.0)
                    {
                        parts.push(Part {
                            kind: PartType::Integer,
                            value: part.value[start..offset].to_owned(),
                        });
                        parts.push(Part {
                            kind: PartType::Group,
                            value: self.data.symbols.group.clone(),
                        });
                        start = offset;
                    }
                    remaining -= 1;
                }
                parts.push(Part {
                    kind: PartType::Integer,
                    value: part.value[start..].to_owned(),
                });
            }
            if !digital {
                let coefficient = numeric.coefficient.as_deref().ok_or(Error::Heap)?;
                let operand = self.data.plural_operand(coefficient)?;
                parts = number::duration_unit(
                    self.data.plural(&operand)?,
                    self.data.unit(i, &self.units[i].style)?,
                    Some(&operand),
                    parts,
                )?;
                // A unit prefix may end in a space immediately before a
                // directional sign literal. ICU returns a single literal
                // for this run, bounded by the current unit.
                parts.dedup_by(|next, prev| {
                    if next.kind == PartType::Literal && prev.kind == PartType::Literal {
                        prev.value.push_str(&next.value);
                        true
                    } else {
                        false
                    }
                });
            }
            let unit = DURATION_UNITS[i].trim_end_matches('s');
            if !digital || !clock {
                groups.push(Vec::new())
            }
            let group = groups.last_mut().ok_or(Error::Heap)?;
            if digital && clock {
                group.push(Field::literal(&self.data.separator))
            }
            clock = digital;
            group.extend(parts.into_iter().map(|part| Field {
                value: part.value,
                kind: number::part_name(part.kind),
                unit: Some(unit),
            }));
        }
        let mut result = Vec::new();
        let count = groups.len();
        for (i, group) in groups.into_iter().enumerate() {
            if i > 0 {
                let separator = self.data.gap(i, count);
                if !separator.is_empty() {
                    result.push(Field::literal(separator))
                }
            }
            result.extend(group);
        }
        Ok(result)
    }
}
