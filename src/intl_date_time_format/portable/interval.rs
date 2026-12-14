// SPDX-License-Identifier: BSD-3-Clause
//! Project local fields into the pinned interval layouts. Numbers, names,
//! zone offsets and the two endpoints are always computed at runtime.
use super::{Format, Part};
use std::sync::OnceLock;

fn layout(column: usize, pattern: &str, field: usize) -> Option<&'static str> {
    type Row = (usize, &'static str, &'static str);
    static ROWS: OnceLock<Vec<Row>> = OnceLock::new();
    static LAYOUTS: OnceLock<Vec<&str>> = OnceLock::new();
    let rows = ROWS.get_or_init(|| {
        include_str!("../intervals.tsv")
            .lines()
            .map(|line| {
                let (col, rest) = line.split_once('\t').unwrap();
                let (key, indices) = rest.split_once('\t').unwrap();
                (col.parse().unwrap(), key, indices)
            })
            .collect()
    });
    let index = rows
        .binary_search_by_key(&(column, pattern), |r| (r.0, r.1))
        .ok()?;
    let id: usize = rows[index].2.split(',').nth(field)?.parse().ok()?;
    LAYOUTS
        .get_or_init(|| include_str!("../layouts.tsv").lines().collect())
        .get(id)
        .copied()
}

fn literal(text: &str) -> Part {
    Part {
        kind: "literal",
        value: text.to_owned(),
        source: "shared",
    }
}

fn expanded(mut left: Vec<Part>, mut right: Vec<Part>) -> Vec<Part> {
    for p in &mut left {
        p.source = "startRange";
    }
    for p in &mut right {
        p.source = "endRange";
    }
    left.push(literal(" – "));
    left.extend(right);
    left
}

struct Endpoint {
    parts: Vec<Part>,
    local: i64,
}

impl Endpoint {
    fn day(&self) -> i64 {
        self.local.div_euclid(86_400_000)
    }

    fn date(&self) -> (i32, u8, u8) {
        let (y, m, d) = crate::calendar::year_month_day_from_days(self.day() as i32);
        (y, m as u8 + 1, d as u8)
    }

    fn find(&self, kind: &str) -> Option<&str> {
        self.parts
            .iter()
            .find(|p| p.kind == kind)
            .map(|p| p.value.as_str())
    }
}

impl Format {
    pub(in crate::intl_date_time_format) fn range(
        &self,
        start: f64,
        end: f64,
        _hc: Option<&str>,
    ) -> Option<Vec<Part>> {
        let endpoint = |t| {
            Some(Endpoint {
                parts: self.parts(t)?,
                local: t as i64 + i64::from(self.offset_at(t as i64)),
            })
        };
        let mut a = endpoint(start)?;
        let mut b = endpoint(end)?;
        let same_day = a.day() == b.day();
        let date = !self.date_pattern.is_empty();
        let time = !self.clock_pattern.is_empty();
        if a.local == b.local || (same_day && !time) {
            return Some(a.parts);
        }
        if !same_day && date && time {
            // Combined day-to-day intervals use the skeleton's hour
            // width. Twelve-hour fields lose their optional leading zero.
            for part in a
                .parts
                .iter_mut()
                .chain(&mut b.parts)
                .filter(|p| p.kind == "hour")
            {
                if self.clock_pattern.contains("hh") && part.value.starts_with(self.glyphs[0]) {
                    part.value.remove(0);
                } else if self.clock_pattern.contains("HH") && part.value.chars().count() == 1 {
                    part.value.insert(0, self.glyphs[0]);
                }
            }
            return Some(expanded(a.parts, b.parts));
        }
        let mut prefix = Vec::new();
        let (pattern, field) = if time {
            // ICU chooses the first differing local calendar field.
            let rank = [86_400_000, 43_200_000, 3_600_000, 60_000, 1000, 1]
                .iter()
                .position(|&unit| a.local.div_euclid(unit) != b.local.div_euclid(unit))?;
            if date {
                let pos = a.parts.iter().position(|p| {
                    matches!(
                        p.kind,
                        "hour" | "minute" | "second" | "dayPeriod" | "fractionalSecond"
                    )
                })?;
                prefix.extend_from_slice(&a.parts[..pos]);
                if let Some(last) = prefix.last_mut().filter(|p| p.kind == "literal") {
                    last.value = if self.id == "ar-EG" { "، " } else { ", " }.to_owned();
                }
            }
            (self.clock_pattern, rank)
        } else {
            let (y, m, _) = a.date();
            let (year, month, _) = b.date();
            let rank = if y != year {
                0
            } else if m != month {
                1
            } else {
                2
            };
            (self.date_pattern, rank)
        };
        let zone = self
            .pattern
            .chars()
            .next_back()
            .filter(|c| matches!(c, 'z' | 'v' | 'O'));
        let zoned;
        let pattern = if time
            && !pattern.ends_with('z')
            && (matches!(zone, Some('z' | 'v'))
                || (zone == Some('O') && same_day && !date && pattern.contains('s')))
        {
            zoned = format!("{pattern} z");
            &zoned
        } else {
            pattern
        };
        let template = layout(self.column, pattern, field)?;
        if template == "-" {
            return Some(a.parts);
        }
        // ICU rebuilds the date prefix from the reduced skeleton for
        // second-precision combined intervals without a matching layout.
        if self.id == "de-DE"
            && self.clock_pattern.contains('s')
            && matches!(self.date_pattern, "dd.MM.y" | "dd.MM.yy")
        {
            for part in &mut prefix {
                if matches!(part.kind, "month" | "day") && part.value.starts_with(self.glyphs[0]) {
                    part.value.remove(0);
                }
            }
        }
        let mut result = prefix;
        for token in template.split_terminator('|') {
            let (source, side) = match token.as_bytes().first()? {
                b'<' => ("startRange", &a),
                b'>' => ("endRange", &b),
                b'=' => ("shared", &a),
                _ => return None,
            };
            let kind = match token.as_bytes().get(1)? {
                b':' => "literal",
                b'G' => "era",
                b'y' => "year",
                b'M' => "month",
                b'd' => "day",
                b'E' => "weekday",
                b'h' => "hour",
                b'm' => "minute",
                b's' => "second",
                b'S' => "fractionalSecond",
                b'a' => "dayPeriod",
                b'z' => "timeZoneName",
                _ => return None,
            };
            let spec = token.get(2..)?;
            let value = if kind == "literal" {
                // Interval punctuation comes from the layout, except for
                // the fractional separator chosen by the numbering system.
                if result.last().is_some_and(|p| p.kind == "second") {
                    side.parts
                        .windows(3)
                        .find(|w| {
                            w[0].kind == "second"
                                && w[1].kind == "literal"
                                && w[2].kind == "fractionalSecond"
                        })
                        .map_or_else(|| spec.to_owned(), |w| w[1].value.clone())
                } else {
                    spec.to_owned()
                }
            } else if kind == "timeZoneName" {
                // Compact shared suffixes describe the end. Combined
                // same-day date and clock intervals abbreviate zone names.
                let (endpoint, instant) = if source == "endRange" || source == "shared" {
                    (&b, end)
                } else {
                    (&a, start)
                };
                if date || source == "shared" {
                    self.zone(zone?, false, self.offset_at(instant as i64))?
                } else {
                    endpoint.find(kind)?.to_owned()
                }
            } else if kind == "era" && spec == "4" {
                self.name("era", "long", usize::from(side.date().0 > 0))?
            } else if kind == "dayPeriod" && self.clock_pattern.contains('B') {
                // ICU uses the abbreviated flexible period in intervals.
                // A single suffix describes the end of the interval.
                let period = if source == "shared" { &b } else { side };
                let hour = period.local.div_euclid(3_600_000).rem_euclid(24);
                self.name("dayPeriod", "short", hour as usize)?
            } else if let Some(text) = side.find(kind) {
                match spec {
                    "1" if text.chars().count() == 2 => {
                        text.strip_prefix(self.glyphs[0]).unwrap_or(text).to_owned()
                    }
                    "2" if text.chars().count() == 1 => format!("{}{text}", self.glyphs[0]),
                    _ => text.to_owned(),
                }
            } else {
                // When a larger unit changes ICU can insert date fields
                // that were absent in both ordinary endpoint patterns.
                let (y, m, d) = side.date();
                let n = match kind {
                    "year" => {
                        if y > 0 {
                            y
                        } else {
                            1 - y
                        }
                    }
                    "month" => i32::from(m),
                    "day" => i32::from(d),
                    _ => return None,
                };
                self.digits(if spec == "2" {
                    format!("{n:02}")
                } else {
                    n.to_string()
                })
            };
            result.push(Part {
                kind,
                source,
                value,
            });
        }
        Some(result)
    }
}
