// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Intl.DateTimeFormat resolution, UTS 35 patterns and field partitions.
//! Adapted from WebKit runtime/IntlDateTimeFormat.cpp at 6468bf53e0a3.
/*
 * Copyright (C) 2015 Andy VanWagoner (andy@vanwagoner.family)
 * Copyright (C) 2016-2025 Apple Inc. All rights reserved.
 * Copyright (C) 2026 Igalia S.L.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */

use crate::intl::{self, services};
#[cfg(feature = "system-icu")]
mod icu;
mod partial;
#[cfg(not(feature = "system-icu"))]
mod portable;
pub(crate) mod temporal;

/// Locales with portable Gregorian data.
pub const SUPPORTED_LOCALES: &[&str] = &[
    "en", "en-US", "en-GB", "de", "de-DE", "fr", "fr-FR", "ar", "ar-EG",
];

pub(crate) fn available() -> &'static [String] {
    static IDS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    #[cfg(feature = "system-icu")]
    let ids = services::locales().iter().map(|row| row[0]);
    #[cfg(not(feature = "system-icu"))]
    let ids = SUPPORTED_LOCALES.iter().copied();
    IDS.get_or_init(|| ids.map(str::to_owned).collect())
}

/// Locale used when the requested list matches nothing.
pub const DEFAULT_LOCALE: &str = "en-US";

/// Observable read order after localeMatcher. Keep argument positions in
/// intl_datetime_create in sync with this list.
pub(crate) const OPTION_KEYS: [&str; 19] = [
    "calendar",
    "numberingSystem",
    "hour12",
    "hourCycle",
    "timeZone",
    "weekday",
    "era",
    "year",
    "month",
    "day",
    "dayPeriod",
    "hour",
    "minute",
    "second",
    "fractionalSecondDigits",
    "timeZoneName",
    "formatMatcher",
    "dateStyle",
    "timeStyle",
];

pub(crate) fn validate_option(name: &str, value: &str) -> Result<(), FormatError> {
    let choices = match name {
        "calendar" | "numberingSystem" => {
            if crate::intl::is_unicode_locale_identifier_type(value) {
                return Ok(());
            }
            let label = if name == "calendar" {
                "calendar"
            } else {
                "numbering system"
            };
            return Err(FormatError::Range(format!(
                "{name} is not a well-formed {label} value"
            )));
        }
        "timeZone" => return resolve_time_zone(Some(value)).map(|_| ()),
        "hourCycle" => &["h11", "h12", "h23", "h24"][..],
        "era" | "weekday" | "dayPeriod" => &["narrow", "short", "long"],
        "month" => &["2-digit", "numeric", "narrow", "short", "long"],
        "timeZoneName" => &[
            "short",
            "long",
            "shortOffset",
            "longOffset",
            "shortGeneric",
            "longGeneric",
        ],
        "formatMatcher" => &["basic", "best fit"],
        "dateStyle" | "timeStyle" => &["full", "long", "medium", "short"],
        _ => &["2-digit", "numeric"],
    };
    if choices.contains(&value) {
        return Ok(());
    }
    let last = choices.len() - 1;
    let prefix = if name == "formatMatcher" {
        "either "
    } else {
        ""
    };
    let separator = if last == 1 { " or " } else { ", or " };
    let list = choices[..last]
        .iter()
        .map(|v| format!("{v:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(FormatError::Range(format!(
        "{name} must be {prefix}{list}{separator}{:?}",
        choices[last]
    )))
}

/// A numeric field width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numeric {
    /// `numeric`
    Numeric,
    /// `2-digit`
    TwoDigit,
}

/// A month field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Month {
    /// `numeric`
    Numeric,
    /// `2-digit`
    TwoDigit,
    /// `long`
    Long,
    /// `short`
    Short,
    /// `narrow`
    Narrow,
}

/// A text field style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    /// `long`
    Long,
    /// `short`
    Short,
    /// `narrow`
    Narrow,
}

/// A rejected option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// A malformed option value or an invalid time zone.
    Range(String),
    /// A well-formed option this slice does not render.
    Unsupported(&'static str),
}

/// Option values after the compiler frame read them from the options object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options<'a> {
    /// `calendar`
    pub calendar: Option<&'a str>,
    /// `numberingSystem`
    pub numbering_system: Option<&'a str>,
    /// `timeZone`
    pub time_zone: Option<&'a str>,
    /// `hour12`
    pub hour12: Option<bool>,
    /// `hourCycle`
    pub hour_cycle: Option<&'a str>,
    /// `weekday`
    pub weekday: Option<TextStyle>,
    /// `year`
    pub year: Option<Numeric>,
    /// `month`
    pub month: Option<Month>,
    /// `day`
    pub day: Option<Numeric>,
    /// `hour`
    pub hour: Option<Numeric>,
    /// `minute`
    pub minute: Option<Numeric>,
    /// `second`
    pub second: Option<Numeric>,
    /// Era width.
    pub era: Option<TextStyle>,
    /// Flexible day period.
    pub day_period: Option<TextStyle>,
    /// Precision from 1 to 3.
    pub fractional_digits: Option<u8>,
    /// Zone label style.
    pub zone_name: Option<&'a str>,
    /// Date style.
    pub date_style: Option<&'a str>,
    /// Time style.
    pub time_style: Option<&'a str>,
    /// Option names this slice does not render. A present entry fails
    /// construction instead of being ignored.
    pub unsupported: &'a [&'static str],
}

/// A resolved formatter with a private pattern and one rendering backend.
#[derive(Debug)]
pub struct DateTimeFormat {
    /// BCP-47 locale reported by `resolvedOptions`.
    pub locale: String,
    /// Resolved calendar.
    pub calendar: &'static str,
    /// Resolved numbering system.
    pub numbering_system: &'static str,
    /// IANA time zone identifier.
    pub time_zone: String,
    #[cfg(feature = "system-icu")]
    backend: icu::Format,
    #[cfg(not(feature = "system-icu"))]
    backend: portable::Format,
    fields: Vec<(&'static str, ResolvedValue)>,
    /// `weekday`
    pub weekday: Option<TextStyle>,
    /// `year`
    pub year: Option<Numeric>,
    /// `month`
    pub month: Option<Month>,
    /// `day`
    pub day: Option<Numeric>,
    /// `hour`
    pub hour: Option<Numeric>,
    /// `minute`
    pub minute: Option<Numeric>,
    /// `second`
    pub second: Option<Numeric>,
    /// Resolved hour cycle when an hour is rendered.
    pub hour_cycle: Option<&'static str>,
}

/// One output field or literal, with interval ownership.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// ECMA-402 field name.
    pub kind: &'static str,
    /// Exact text.
    pub value: String,
    /// shared, startRange, or endRange.
    pub source: &'static str,
}

/// A resolved option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedValue {
    /// Locale or option string.
    Text(String),
    /// 12-hour clock.
    Bool(bool),
    /// Fractional second precision.
    Number(u8),
}

fn is_twelve(hc: &str) -> bool {
    matches!(hc, "h11" | "h12")
}
fn cycle_of(c: char) -> Option<&'static str> {
    Some(match c {
        'h' => "h12",
        'H' => "h23",
        'K' => "h11",
        'k' => "h24",
        _ => return None,
    })
}

impl Options<'_> {
    fn skeleton(&self, cycle: Option<&str>) -> String {
        let mut skel = String::new();
        let mut add = |c: char, n: usize| skel.extend(std::iter::repeat_n(c, n));
        let width = |n| match n {
            None => 0,
            Some(Numeric::Numeric) => 1,
            Some(Numeric::TwoDigit) => 2,
        };
        let text = |style, short| match style {
            None => 0,
            Some(TextStyle::Short) => short,
            Some(TextStyle::Long) => 4,
            Some(TextStyle::Narrow) => 5,
        };
        add('E', text(self.weekday, 3));
        add('G', text(self.era, 3));
        add('y', width(self.year));
        add(
            'M',
            match self.month {
                None => 0,
                Some(Month::Numeric) => 1,
                Some(Month::TwoDigit) => 2,
                Some(Month::Short) => 3,
                Some(Month::Long) => 4,
                Some(Month::Narrow) => 5,
            },
        );
        add('d', width(self.day));
        let h = match self.hour12.or_else(|| cycle.map(is_twelve)) {
            None => 'j',
            Some(true) => 'h',
            Some(false) => 'H',
        };
        add(h, width(self.hour));
        add('B', text(self.day_period, 1));
        add('m', width(self.minute));
        add('s', width(self.second));
        add('S', self.fractional_digits.unwrap_or(0).into());
        skel.push_str(match self.zone_name {
            Some("short") => "z",
            Some("long") => "zzzz",
            Some("shortOffset") => "O",
            Some("longOffset") => "OOOO",
            Some("shortGeneric") => "v",
            Some("longGeneric") => "vvvv",
            _ => "",
        });
        skel
    }
}

fn negotiate(
    requested: &[String],
    o: Options,
) -> (
    String,
    String,
    &'static str,
    &'static str,
    Option<&'static str>,
) {
    let matched = intl::lookup_matcher(available(), requested, DEFAULT_LOCALE);
    let row = services::locale(&matched.locale).unwrap();
    let extension = matched
        .extension
        .as_ref()
        .and_then(|ext| intl::LanguageTag::parse(&format!("und{ext}")));
    let mut additions = String::new();
    let mut select = |key: &str, option: Option<&str>, choices: &[&'static str]| {
        let lookup = |value: &str| choices.iter().copied().find(|&v| v == value);
        let requested = extension
            .as_ref()
            .and_then(|tag| tag.keyword_value(key))
            .as_deref()
            .and_then(lookup);
        let value = option.and_then(lookup).or(requested);
        if let Some(ext) = requested
            && Some(ext) == value
        {
            additions.push_str(&format!("-{key}-{ext}"));
        }
        value
    };
    #[cfg(feature = "system-icu")]
    let calendars = {
        let mut ids = services::supported_values("calendar").unwrap();
        ids.extend(["islamic", "islamicc", "ethiopic-amete-alem"]);
        ids
    };
    #[cfg(not(feature = "system-icu"))]
    let calendars = ["gregory", "iso8601"];
    let calendar = select(
        "ca",
        o.calendar.map(str::to_ascii_lowercase).as_deref(),
        &calendars,
    )
    .and_then(services::calendar_id)
    .unwrap_or(row[1]);
    let cycle = if o.hour12.is_some() {
        None
    } else {
        select("hc", o.hour_cycle, &["h11", "h12", "h23", "h24"])
    };
    let systems = services::supported_values("numberingSystem").unwrap();
    let digits = select("nu", o.numbering_system, &systems).unwrap_or(row[2]);
    let mut locale = matched.locale.clone();
    if !additions.is_empty() {
        locale.push_str("-u");
        locale.push_str(&additions);
    }
    // JSC leaves absent ca and nu keys out of the ICU data locale. An
    // explicit default calendar can trigger a different era pattern.
    // Keep that distinction in the formatter cache as well.
    #[cfg(feature = "system-icu")]
    let data_locale = {
        let has = |key| {
            extension
                .as_ref()
                .is_some_and(|tag| tag.keyword_value(key).is_some())
        };
        let ca = o.calendar.is_some() || has("ca");
        let nu = o.numbering_system.is_some() || has("nu");
        let mut id = matched.locale;
        if ca || nu {
            id.push_str("-u");
        }
        if ca {
            id.push_str("-ca-");
            id.push_str(calendar);
        }
        if nu {
            id.push_str("-nu-");
            id.push_str(digits);
        }
        id
    };
    #[cfg(not(feature = "system-icu"))]
    let data_locale = matched.locale;
    (locale, data_locale, calendar, digits, cycle)
}

/// Fully resolved inputs for immutable formatter data. No caller string or
/// object is retained. Keep explicit fields separate from injected defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DateKey {
    locale: String,
    base: String,
    calendar: &'static str,
    numbering_system: &'static str,
    cycle: Option<&'static str>,
    time_zone: String,
    offset: Option<i32>,
    options: Options<'static>,
    #[cfg(feature = "system-icu")]
    style_projection: Option<temporal::Kind>,
}

/// Component requirements of the three Date.prototype locale methods.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DateDefaults {
    Date,
    Time,
    Both,
}

impl DateKey {
    pub(crate) fn resolve(locales: &[String], o: Options) -> Result<Self, FormatError> {
        if let Some(name) = o.unsupported.first() {
            return Err(FormatError::Unsupported(name));
        }
        for (key, value) in [
            ("calendar", o.calendar),
            ("numberingSystem", o.numbering_system),
            ("hourCycle", o.hour_cycle),
            ("timeZoneName", o.zone_name),
            ("dateStyle", o.date_style),
            ("timeStyle", o.time_style),
        ] {
            if let Some(value) = value {
                validate_option(key, value)?;
            }
        }
        if o.fractional_digits.is_some_and(|n| !(1..=3).contains(&n)) {
            return Err(FormatError::Range(
                "fractionalSecondDigits is out of range".into(),
            ));
        }
        let (locale, base, calendar, numbering_system, cycle) = negotiate(locales, o);
        let (time_zone, _offset) = resolve_time_zone(o.time_zone)?;
        let known = |name: Option<&str>| {
            [
                "short",
                "medium",
                "full",
                "long",
                "shortGeneric",
                "longGeneric",
                "shortOffset",
                "longOffset",
            ]
            .into_iter()
            .find(|s| Some(*s) == name)
        };
        let options = Options {
            date_style: known(o.date_style),
            time_style: known(o.time_style),
            zone_name: known(o.zone_name),
            hour_cycle: cycle,
            calendar: Some(calendar),
            numbering_system: Some(numbering_system),
            time_zone: None,
            unsupported: &[],
            ..o
        };
        Ok(Self {
            locale,
            base,
            calendar,
            numbering_system,
            cycle,
            time_zone,
            offset: _offset,
            options,
            #[cfg(feature = "system-icu")]
            style_projection: None,
        })
    }

    pub(crate) fn plain_date(&self) -> Option<Self> {
        let mut key = self.clone();
        let o = &mut key.options;
        let has_date = o.weekday.is_some()
            || o.year.is_some()
            || o.month.is_some()
            || o.day.is_some()
            || o.date_style.is_some();
        if !has_date && o.has_time() {
            return None;
        }
        o.time_style = None;
        o.day_period = None;
        o.hour = None;
        o.minute = None;
        o.second = None;
        o.fractional_digits = None;
        o.zone_name = None;
        key.time_zone = "UTC".to_owned();
        key.offset = Some(0);
        Some(key)
    }

    pub(crate) fn instant(&self) -> Self {
        let mut key = self.clone();
        let o = &mut key.options;
        if !o.has_time()
            && o.weekday.is_none()
            && o.year.is_none()
            && o.month.is_none()
            && o.day.is_none()
            && o.date_style.is_none()
        {
            o.year = Some(Numeric::Numeric);
            o.month = Some(Month::Numeric);
            o.day = Some(Numeric::Numeric);
            o.hour = Some(Numeric::Numeric);
            o.minute = Some(Numeric::Numeric);
            o.second = Some(Numeric::Numeric);
        }
        key
    }
}

impl Options<'_> {
    fn has_time(&self) -> bool {
        self.day_period.is_some()
            || self.hour.is_some()
            || self.minute.is_some()
            || self.second.is_some()
            || self.fractional_digits.is_some()
            || self.time_style.is_some()
    }
}

impl DateTimeFormat {
    /// Construct from canonical locale tags and converted options.
    pub fn new(locales: &[String], o: Options) -> Result<Self, FormatError> {
        Self::from_key(&DateKey::resolve(locales, o)?)
    }

    pub(crate) fn from_key(key: &DateKey) -> Result<Self, FormatError> {
        let DateKey {
            locale,
            base,
            calendar,
            numbering_system,
            cycle,
            time_zone,
            offset: _offset,
            options,
            #[cfg(feature = "system-icu")]
            style_projection,
        } = key.clone();
        let mut o = options;
        let style = o.date_style.is_some() || o.time_style.is_some();
        if !style
            && o.weekday.is_none()
            && o.year.is_none()
            && o.month.is_none()
            && o.day.is_none()
            && o.day_period.is_none()
            && o.hour.is_none()
            && o.minute.is_none()
            && o.second.is_none()
            && o.fractional_digits.is_none()
        {
            o.year = Some(Numeric::Numeric);
            o.month = Some(Month::Numeric);
            o.day = Some(Numeric::Numeric);
        }
        #[cfg(feature = "system-icu")]
        let (backend, pattern) = icu::Format::new(base, &time_zone, o, cycle, style_projection)
            .ok_or(FormatError::Unsupported("ICU date pattern"))?;
        #[cfg(not(feature = "system-icu"))]
        let (backend, pattern) = portable::Format::new(
            &base,
            calendar,
            numbering_system,
            _offset,
            Options {
                time_zone: Some(time_zone.as_str()),
                ..o
            },
            cycle,
        )?;
        let mut fmt = Self {
            locale,
            calendar,
            numbering_system,
            time_zone,
            backend,
            fields: Vec::new(),
            weekday: None,
            year: None,
            month: None,
            day: None,
            hour: None,
            minute: None,
            second: None,
            hour_cycle: None,
        };
        let mut era = None;
        let mut period = None;
        let mut fraction = None;
        let mut zone = None;
        let mut quoted = false;
        let mut chars = pattern.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                quoted = !quoted;
                continue;
            }
            if quoted || !c.is_ascii_alphabetic() {
                continue;
            }
            let mut count = 1;
            while chars.next_if_eq(&c).is_some() {
                count += 1;
            }
            let numeric = Some(if count == 2 {
                Numeric::TwoDigit
            } else {
                Numeric::Numeric
            });
            let text = Some(match count {
                4 => TextStyle::Long,
                5 => TextStyle::Narrow,
                _ => TextStyle::Short,
            });
            match c {
                'G' => era = text,
                'y' => fmt.year = numeric,
                'M' | 'L' => {
                    fmt.month = Some(match count {
                        2 => Month::TwoDigit,
                        3 => Month::Short,
                        4 => Month::Long,
                        5 => Month::Narrow,
                        _ => Month::Numeric,
                    })
                }
                'd' => fmt.day = numeric,
                'E' | 'c' | 'e' => fmt.weekday = text,
                'B' | 'b' => period = text,
                'h' | 'H' | 'k' | 'K' => {
                    fmt.hour_cycle = cycle_of(c);
                    fmt.hour = numeric;
                }
                'm' => fmt.minute = numeric,
                's' => fmt.second = numeric,
                'S' => fraction = Some(count),
                'z' => zone = Some(if count == 4 { "long" } else { "short" }),
                'O' => {
                    zone = Some(if count == 4 {
                        "longOffset"
                    } else {
                        "shortOffset"
                    })
                }
                'v' | 'V' => {
                    zone = Some(if count == 4 {
                        "longGeneric"
                    } else {
                        "shortGeneric"
                    })
                }
                _ => {}
            }
        }
        let fields = &mut fmt.fields;
        let text = |s: &str| ResolvedValue::Text(s.into());
        if let Some(hc) = fmt.hour_cycle {
            fields.push(("hourCycle", text(hc)));
            fields.push(("hour12", ResolvedValue::Bool(is_twelve(hc))));
        }
        let width = |v: TextStyle| match v {
            TextStyle::Long => "long",
            TextStyle::Short => "short",
            TextStyle::Narrow => "narrow",
        };
        let numeric = |v: Numeric| {
            if v == Numeric::Numeric {
                "numeric"
            } else {
                "2-digit"
            }
        };
        if style {
            for (key, value) in [("dateStyle", o.date_style), ("timeStyle", o.time_style)] {
                if let Some(v) = value {
                    fields.push((key, text(v)));
                }
            }
        } else {
            for (key, value) in [
                ("weekday", fmt.weekday.map(width)),
                ("era", era.map(width)),
                ("year", fmt.year.map(numeric)),
                (
                    "month",
                    fmt.month.map(|m| match m {
                        Month::Numeric => "numeric",
                        Month::TwoDigit => "2-digit",
                        Month::Long => "long",
                        Month::Short => "short",
                        Month::Narrow => "narrow",
                    }),
                ),
                ("day", fmt.day.map(numeric)),
                ("dayPeriod", period.map(width)),
                ("hour", fmt.hour.map(numeric)),
                ("minute", fmt.minute.map(numeric)),
                ("second", fmt.second.map(numeric)),
            ] {
                if let Some(v) = value {
                    fields.push((key, text(v)));
                }
            }
            if let Some(n) = fraction {
                fields.push(("fractionalSecondDigits", ResolvedValue::Number(n)));
            }
            if let Some(v) = zone {
                fields.push(("timeZoneName", text(v)));
            }
        }
        Ok(fmt)
    }

    /// Field partitions of a finite clipped time.
    pub fn parts(&self, time: f64) -> Option<Vec<Part>> {
        #[cfg(not(feature = "system-icu"))]
        return self.backend.parts(time);
        #[cfg(feature = "system-icu")]
        {
            let mut parts = self.backend.parts(time)?;
            // WebKit's proposalEraOverrideString: ICU has no pre-Hijra
            // era and exposes a different Coptic era before its epoch.
            let era = match self.calendar {
                "islamic-civil" | "islamic-umalqura" if time < -42_521_558_822_000. => {
                    "Before Hijra"
                }
                "islamic-tbla" if time < -42_521_645_222_000. => "Before Hijra",
                "coptic" if time < -53_184_182_822_000. => "Anno Martyrum",
                _ => return Some(parts),
            };
            if let Some(part) = parts.iter_mut().find(|p| p.kind == "era") {
                part.value = era.to_owned();
                if era == "Before Hijra"
                    && let Some(year) = parts.iter_mut().find(|p| p.kind == "year")
                {
                    let y = 1 - self.backend.year_at(time)?;
                    year.value = if self.year == Some(Numeric::TwoDigit) {
                        format!("{:02}", y.rem_euclid(100))
                    } else {
                        y.to_string()
                    };
                }
            } else if self.fields.iter().any(|(key, _)| *key == "era") {
                if parts
                    .last()
                    .is_none_or(|part| !part.value.ends_with(char::is_whitespace))
                {
                    parts.push(Part {
                        kind: "literal",
                        value: " ".into(),
                        source: "shared",
                    });
                }
                parts.push(Part {
                    kind: "era",
                    value: era.into(),
                    source: "shared",
                });
            }
            Some(parts)
        }
    }

    /// Field partitions for a pair of clipped finite dates.
    pub fn range(&self, start: f64, end: f64) -> Option<Vec<Part>> {
        self.backend.range(start, end, self.hour_cycle)
    }

    /// Render an epoch millisecond value.
    pub fn format(&self, time: f64) -> String {
        self.parts(time)
            .expect("valid clipped date")
            .into_iter()
            .map(|p| p.value)
            .collect()
    }

    /// Options in the order required by resolvedOptions().
    pub fn resolved(&self) -> Vec<(&'static str, ResolvedValue)> {
        let mut fields = vec![
            ("locale", ResolvedValue::Text(self.locale.clone())),
            ("calendar", ResolvedValue::Text(self.calendar.into())),
            (
                "numberingSystem",
                ResolvedValue::Text(self.numbering_system.into()),
            ),
            ("timeZone", ResolvedValue::Text(self.time_zone.clone())),
        ];
        fields.extend_from_slice(&self.fields);
        fields
    }
}

// ECMA-402 accepts signed HH, HHMM and HH:MM offsets. A sign on zero
// is canonicalized to '+'. Named Etc/GMT zones use the opposite sign.
fn offset_minutes(zone: &str) -> Option<i32> {
    let (sign, rest) = zone.as_bytes().split_first()?;
    if !matches!(sign, b'+' | b'-') {
        return None;
    }
    let digit = |c: u8| c.is_ascii_digit().then(|| i32::from(c - b'0'));
    let (h, m) = match *rest {
        [a, b] => (digit(a)? * 10 + digit(b)?, 0),
        [a, b, c, d] | [a, b, b':', c, d] => {
            (digit(a)? * 10 + digit(b)?, digit(c)? * 10 + digit(d)?)
        }
        _ => return None,
    };
    (h < 24 && m < 60).then_some((h * 60 + m) * if *sign == b'-' { -1 } else { 1 })
}

pub(crate) fn resolve_time_zone(zone: Option<&str>) -> Result<(String, Option<i32>), FormatError> {
    let Some(zone) = zone else {
        return resolve_time_zone(Some(&host_time_zone()));
    };
    if let Some(minutes) = offset_minutes(zone) {
        let sign = if minutes < 0 { '-' } else { '+' };
        let id = format!("{sign}{:02}:{:02}", minutes.abs() / 60, minutes.abs() % 60);
        return Ok((id, Some(minutes * 60_000)));
    }
    let invalid = || FormatError::Range(format!("invalid time zone: {zone}"));
    let named = crate::intl::services::named_zone(zone).ok_or_else(invalid)?;
    let zone = named.identifier;
    if named.primary == "UTC" {
        return Ok((zone.to_owned(), Some(0)));
    }
    if zone
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Etc/GMT"))
    {
        let suffix = &zone[7..];
        let (sign, hours) = match suffix.as_bytes() {
            [sign @ (b'+' | b'-'), rest @ ..] => (*sign, rest),
            _ => return Err(invalid()),
        };
        if hours.is_empty()
            || hours.len() > 2
            || hours.len() == 2 && hours[0] == b'0'
            || !hours.iter().all(u8::is_ascii_digit)
        {
            return Err(invalid());
        }
        let n: i32 = suffix[1..].parse().map_err(|_| invalid())?;
        let offset = if sign == b'+' { -n } else { n };
        if !(-12..=14).contains(&offset) {
            return Err(invalid());
        }
        return Ok((format!("Etc/GMT{suffix}"), Some(offset * 3_600_000)));
    }
    // The inventory already validated the name. Let the selected backend
    // bind the zone once, when constructing its formatter.
    Ok((zone.to_owned(), None))
}

fn host_time_zone() -> String {
    #[cfg(not(feature = "system-icu"))]
    if let Ok(tz) = std::env::var("TZ")
        && let Some(zone) = services::named_zone(tz.trim_start_matches(':'))
    {
        return zone.primary.to_owned();
    }
    #[cfg(feature = "system-icu")]
    {
        if let Ok(cache) = crate::date_zone::DateCache::host() {
            let id = cache.time_zone_id();
            if let Some(zone) = crate::intl::services::named_zone(id) {
                return zone.primary.to_owned();
            }
        }
    }
    "UTC".into()
}
