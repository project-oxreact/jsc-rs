// SPDX-License-Identifier: BSD-3-Clause
//! Portable Gregorian formatter. The snapshot factors date and time
//! skeletons separately to avoid a Cartesian product of all fields.
use super::{FormatError, Options, Part, is_twelve};
use crate::intl::services::{ZoneRules, named_zone};
use std::{collections::HashMap, sync::OnceLock};

#[derive(Debug)]
pub(super) struct Format {
    pattern: String,
    id: &'static str,
    glyphs: [char; 10],
    offset: i32,
    rules: Option<ZoneRules>,
    gmt: bool,
}

fn pattern(key: &str, column: usize) -> Result<&'static str, FormatError> {
    if key.is_empty() {
        return Ok("");
    }
    static TABLE: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    let rows = TABLE.get_or_init(|| {
        include_str!("patterns.tsv")
            .lines()
            .map(|r| r.split_once('\t').unwrap())
            .collect()
    });
    rows.get(key)
        .and_then(|r| r.split('\t').nth(column))
        .ok_or(FormatError::Unsupported("date pattern"))
}

impl Format {
    pub(super) fn new(
        base: &str,
        calendar: &str,
        system: &str,
        offset: Option<i32>,
        o: Options,
        cycle: Option<&str>,
    ) -> Result<(Self, String), FormatError> {
        let column = match base {
            "en-GB" => 1,
            "de" | "de-DE" => 2,
            "fr" | "fr-FR" => 3,
            "ar" | "ar-EG" => 4,
            _ => 0,
        };
        let id = ["en-US", "en-GB", "de-DE", "fr-FR", "ar-EG"][column];
        let col = if calendar == "iso8601" { 5 } else { column };
        let mut skel = o.skeleton(cycle);
        let zone = skel.split_off(skel.find(['z', 'v', 'O']).unwrap_or(skel.len()));
        let time = skel.split_off(
            skel.find(['j', 'h', 'H', 'B', 'm', 's', 'S'])
                .unwrap_or(skel.len()),
        );
        let date = pattern(
            &o.date_style.map(|s| format!("date-{s}")).unwrap_or(skel),
            col,
        )?;
        let mut clock = pattern(
            &o.time_style.map(|s| format!("time-{s}")).unwrap_or(time),
            col,
        )?
        .to_owned();
        if let Some(style) = o.time_style
            && let Some(twelve) = o.hour12.or_else(|| cycle.map(is_twelve))
            && twelve != clock.contains('h')
        {
            let hour = if twelve { "h" } else { "HH" };
            let rest = if style == "short" { "mm" } else { "mmss" };
            clock = pattern(&format!("{hour}{rest}"), col)?.to_owned();
            clock.push_str(match style {
                "full" => " zzzz",
                "long" => " z",
                _ => "",
            });
        }
        if let Some(hc) = cycle {
            if hc == "h24" {
                clock = clock.replace('H', "k");
            }
            if hc == "h11" {
                clock = clock.replace('h', "K");
            }
        }
        let mut numbers = include_str!("numbers.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find_map(|(id, data)| (id == system).then_some(data))
            .ok_or(FormatError::Unsupported("date numbering system"))?
            .split('\t');
        let glyphs = numbers
            .next()
            .and_then(|s| s.chars().collect::<Vec<_>>().try_into().ok())
            .ok_or(FormatError::Unsupported("date digits"))?;
        // Only the literal between seconds and fractional seconds changes.
        // Month punctuation and any quoted text in the pattern stay intact.
        if let Some(index) = clock.find('S')
            && let Some((point, _)) = clock[..index].char_indices().next_back()
            && clock[..point].ends_with('s')
        {
            let separator = numbers
                .nth(col)
                .ok_or(FormatError::Unsupported("date decimal"))?;
            clock.replace_range(point..index, separator);
        }
        let mut result = date.to_owned();
        if !clock.is_empty() || !zone.is_empty() {
            if !date.is_empty() {
                let join = if date.contains("MMMM") && !date.contains("MMMMM") {
                    [" 'at' ", " 'at' ", " 'um' ", " 'à' ", " في "][column]
                } else if (column == 3 && !date.contains("MMM"))
                    || (date.starts_with('E') && !date.contains('d') && column != 2)
                {
                    " "
                } else if column == 4 {
                    "، "
                } else {
                    ", "
                };
                result.push_str(join);
            }
            if !clock.is_empty() && !zone.is_empty() {
                clock.push(' ');
            }
            result.push_str(&clock);
            result.push_str(&zone);
        }
        let rules = if offset.is_none() {
            Some(
                o.time_zone
                    .and_then(named_zone)
                    .and_then(|z| z.rules())
                    .ok_or(FormatError::Unsupported("zone rules"))?,
            )
        } else {
            None
        };
        let gmt = o
            .time_zone
            .is_some_and(|z| z.to_ascii_uppercase().contains("GMT") || z.starts_with(['+', '-']));
        Ok((
            Self {
                pattern: result.clone(),
                id,
                offset: offset.unwrap_or_default(),
                rules,
                glyphs,
                gmt,
            },
            result,
        ))
    }

    fn digits(&self, text: String) -> String {
        if self.glyphs[0] == '0' {
            return text;
        }
        text.chars()
            .map(|c| c.to_digit(10).map(|n| self.glyphs[n as usize]).unwrap_or(c))
            .collect()
    }

    fn name(&self, field: &str, width: &str, index: usize) -> Option<String> {
        let mut row = include_str!("names.tsv").lines().find_map(|line| {
            let mut values = line.split('\t');
            (values.next()? == self.id && values.next()? == field && values.next()? == width)
                .then_some(values)
        })?;
        row.nth(index).map(str::to_owned)
    }

    fn offset_at(&self, ms: i64) -> i32 {
        self.rules.map_or(self.offset, |rules| rules.offset_at(ms))
    }

    fn zone(&self, c: char, long: bool, offset: i32) -> Option<String> {
        let width = match (c, long) {
            ('O', true) => "longOffset",
            ('O', false) => "shortOffset",
            ('v', true) => "longGeneric",
            ('v', false) => "shortGeneric",
            (_, true) => "long",
            (_, false) => "short",
        };
        if offset == 0 && c != 'O' && self.rules.is_none() {
            return self.name(if self.gmt { "gmt" } else { "timeZoneName" }, width, 0);
        }
        let sign = match (offset < 0, self.id) {
            (true, "fr-FR") => '−',
            (true, _) => '-',
            _ => '+',
        };
        let seconds = offset.abs() / 1000;
        let minutes = seconds / 60;
        let (h, m) = (minutes / 60, minutes % 60);
        let prefix = match self.id {
            "fr-FR" => "UTC",
            "ar-EG" => "غرينتش",
            _ => "GMT",
        };
        let value = if seconds % 60 != 0 {
            let hour = if long {
                format!("{h:02}")
            } else {
                h.to_string()
            };
            format!("{hour}:{m:02}:{:02}", seconds % 60)
        } else if long {
            format!("{h:02}:{m:02}")
        } else if m == 0 {
            h.to_string()
        } else {
            format!("{h}:{m:02}")
        };
        Some(self.digits(format!("{prefix}{sign}{value}")))
    }

    pub(super) fn parts(&self, ms: f64) -> Option<Vec<Part>> {
        let offset = self.offset_at(ms as i64);
        let local = ms as i64 + i64::from(offset);
        let days = local.div_euclid(86400000);
        let (year, month, day) = crate::calendar::year_month_day_from_days(days as i32);
        let hour = local.div_euclid(3600000).rem_euclid(24);
        let mut chars = self.pattern.chars().peekable();
        let mut quoted = false;
        let mut literal = String::new();
        let mut parts = Vec::new();
        let mut push = |kind, value| {
            parts.push(Part {
                kind,
                value,
                source: "shared",
            })
        };
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.next_if_eq(&c).is_some() {
                    literal.push(c);
                } else {
                    quoted = !quoted;
                }
                continue;
            }
            if quoted || !c.is_ascii_alphabetic() {
                literal.push(c);
                continue;
            }
            if !literal.is_empty() {
                push("literal", std::mem::take(&mut literal));
            }
            let mut n = 1;
            while chars.next_if_eq(&c).is_some() {
                n += 1;
            }
            let width = match n {
                4 => "long",
                5 => "narrow",
                _ => "short",
            };
            let num = |value: i64| self.digits(format!("{value:0n$}"));
            let (kind, value) = match c {
                'G' => ("era", self.name("era", width, usize::from(year > 0))?),
                'y' => {
                    let y = i64::from(if year <= 0 { 1 - year } else { year });
                    ("year", num(if n == 2 { y % 100 } else { y }))
                }
                'M' | 'L' if n < 3 => ("month", num(month as i64 + 1)),
                'M' | 'L' => (
                    "month",
                    self.name(
                        if c == 'M' { "format-month" } else { "month" },
                        width,
                        month as usize,
                    )?,
                ),
                'd' => ("day", num(day as i64)),
                'E' | 'c' | 'e' => (
                    "weekday",
                    self.name(
                        if c == 'c' {
                            "weekday"
                        } else {
                            "format-weekday"
                        },
                        width,
                        (days + 4).rem_euclid(7) as usize,
                    )?,
                ),
                'H' => ("hour", num(hour)),
                'h' => ("hour", num((hour + 11) % 12 + 1)),
                'k' => ("hour", num((hour + 23) % 24 + 1)),
                'K' => ("hour", num(hour % 12)),
                'm' => ("minute", num(local.div_euclid(60000).rem_euclid(60))),
                's' => ("second", num(local.div_euclid(1000).rem_euclid(60))),
                'S' => (
                    "fractionalSecond",
                    num(local.rem_euclid(1000) / 10i64.pow(3 - n as u32)),
                ),
                'a' => (
                    "dayPeriod",
                    self.name("dayPeriod", "am", (hour / 12) as usize)?,
                ),
                'B' | 'b' => ("dayPeriod", self.name("dayPeriod", width, hour as usize)?),
                'z' | 'v' | 'O' => ("timeZoneName", self.zone(c, n == 4, offset)?),
                _ => return None,
            };
            push(kind, value);
        }
        if !literal.is_empty() {
            push("literal", literal);
        }
        Some(parts)
    }
}

impl Format {
    pub(super) fn range(&self, start: f64, end: f64, _hc: Option<&str>) -> Option<Vec<Part>> {
        let mut left = self.parts(start)?;
        let mut right = self.parts(end)?;
        let day = |t: f64| (t as i64 + i64::from(self.offset_at(t as i64))).div_euclid(86_400_000);
        let same_day = day(start) == day(end);
        let has = |kind| left.iter().any(|p| p.kind == kind);
        let has_date = has("day") || has("month") || has("year") || has("weekday");
        let clock = has("hour");
        let same =
            |kind| left.iter().find(|p| p.kind == kind) == right.iter().find(|p| p.kind == kind);
        let mut lo = 0;
        let mut hi = left.len();
        let mut separator = " – ";
        let mut suffix = "";
        if !same_day && !has_date {
            let column = match self.id {
                "en-GB" => 1,
                "de-DE" => 2,
                "fr-FR" => 3,
                "ar-EG" => 4,
                _ => 0,
            };
            let join = match column {
                3 => " ",
                4 => "، ",
                _ => ", ",
            };
            let combined = Self {
                pattern: format!("{}{join}{}", pattern("yMd", column).ok()?, self.pattern),
                ..*self
            };
            left = combined.parts(start)?;
            right = combined.parts(end)?;
            hi = left.len();
        } else if left == right {
            return Some(left);
        } else if same_day && clock {
            lo = left.iter().position(|p| p.kind == "hour")?;
            if same("dayPeriod") && hi >= 2 && left[hi - 1].kind == "dayPeriod" {
                hi -= 2;
            }
            if matches!(self.id, "ar-EG" | "de-DE") {
                separator = "–";
            }
            if self.id == "de-DE" && has("minute") && !has("second") {
                suffix = " Uhr";
            }
        } else if !clock
            && has("day")
            && has("month")
            && same("year")
            && (self.pattern.contains("MMM") || self.id == "de-DE")
        {
            let day_index = left.iter().position(|p| p.kind == "day")?;
            let month_index = left.iter().position(|p| p.kind == "month")?;
            let equal_month = same("month");
            if !has("weekday") {
                lo = if equal_month {
                    day_index
                } else {
                    day_index.min(month_index)
                };
                hi = if equal_month {
                    day_index + 1
                } else {
                    day_index.max(month_index) + 1
                };
            }
            if self.id == "de-DE" && !self.pattern.contains("MMM") {
                for parts in [&mut left, &mut right] {
                    for index in [day_index, month_index] {
                        if parts[index].value.chars().count() == 1 {
                            parts[index].value.insert(0, self.glyphs[0]);
                        }
                    }
                }
            }
            if equal_month {
                separator = match self.id {
                    "de-DE" => ".–",
                    "fr-FR" | "ar-EG" | "en-GB" => "–",
                    _ => " – ",
                };
            }
        }
        let mut result = left.get(..lo)?.to_vec();
        let literal = |text: &str| Part {
            kind: "literal",
            value: text.to_owned(),
            source: "shared",
        };
        for (parts, source) in [(&mut left, "startRange"), (&mut right, "endRange")] {
            if source == "endRange" {
                result.push(literal(separator));
            }
            for p in parts.get_mut(lo..hi)? {
                p.source = source;
                result.push(p.clone());
            }
        }
        result.extend_from_slice(left.get(hi..)?);
        if !suffix.is_empty() {
            result.push(literal(suffix));
        }
        Some(result)
    }
}
