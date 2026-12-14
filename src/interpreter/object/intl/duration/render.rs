// SPDX-License-Identifier: BSD-3-Clause
//! PartitionDurationFormatPattern. Preserve an exact integer coefficient
//! when combining subsecond fields, including values above 2^53.
use super::*;
use crate::intl_number_format::{
    NumberFormatOptions, RoundingMode, Style, UnitDisplay, UseGrouping,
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
    fn number(&self, i: usize, scale: usize) -> Result<&number::Formatter, Error> {
        let unit = &self.units[i];
        if let Some(f) = unit.number.get() {
            return Ok(f);
        }
        let mut options = NumberFormatOptions::default();
        if numeric(&unit.style) {
            options.use_grouping = Some(UseGrouping::False);
            if unit.style == "2-digit" {
                options.minimum_integer_digits = Some(2)
            }
        } else {
            options.style = Some(Style::Unit);
            options.unit = Some(DURATION_UNITS[i].trim_end_matches('s').to_owned());
            options.unit_display = Some(match unit.style.as_str() {
                "long" => UnitDisplay::Long,
                "narrow" => UnitDisplay::Narrow,
                _ => UnitDisplay::Short,
            });
        }
        if scale != 0 {
            options.rounding_mode = Some(RoundingMode::Trunc);
            options.minimum_fraction_digits = Some(self.digits.unwrap_or(0));
            options.maximum_fraction_digits = Some(self.digits.unwrap_or(9));
        }
        let mut f = number::Formatter::new(
            std::slice::from_ref(&self.data.base),
            Some(self.data.source.clone()),
            options,
            Value::UNDEFINED,
        )
        .map_err(|_| Error::Heap)?;
        if f.locale() != self.data.base {
            f.duration_patterns(&self.data.base)
                .map_err(|_| Error::Heap)?;
        }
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
            let sign = if negative && groups.is_empty() {
                "-"
            } else {
                ""
            };
            let exact = format!("{sign}{}e-{scale}", value.unsigned_abs());
            let parts = self.number(i, scale)?.parts(&R::text(&exact))?;
            let unit = DURATION_UNITS[i].trim_end_matches('s');
            if !digital || !clock {
                groups.push(Vec::new())
            }
            let group = groups.last_mut().ok_or(Error::Heap)?;
            if digital && clock {
                group.push(Field::literal(self.data.separator))
            }
            clock = digital;
            group.extend(parts.into_iter().map(|part| Field {
                value: self.data.localize(&part),
                kind: number::part_name(part.kind),
                unit: Some(unit),
            }));
        }
        let mut result = Vec::new();
        let count = groups.len() as u32;
        for (i, group) in groups.into_iter().enumerate() {
            if i > 0 {
                let text: Vec<u16> = group.iter().flat_map(|p| p.value.encode_utf16()).collect();
                let separator = self.list.separator(i as u32, count, &text);
                if !separator.is_empty() {
                    result.push(Field::literal(separator))
                }
            }
            result.extend(group);
        }
        Ok(result)
    }
}
