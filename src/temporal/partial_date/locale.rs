// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
/*
 * Copyright (C) 2022 Apple Inc. All rights reserved.
 * Copyright (C) 2022 Sony Interactive Entertainment Inc.
 * Copyright (C) 2025 Igalia, S.L. All rights reserved.
 * Copyright (C) 2026 Apple Inc. All rights reserved.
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
//! Locale option checks and formatting for the partial date VM adapters.
#[cfg(not(feature = "system-icu"))]
use super::{CalendarId, PartialDate, PartialKind, TemporalError};

// DateTimeFormat step order after localeMatcher. The VM performs conversion
// and validation of each field before getting the next one.
pub(crate) const LOCALE_OPTIONS: [&str; 19] = [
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

pub(crate) fn valid_locale_option(key: &str, value: &str) -> bool {
    match key {
        "calendar" | "numberingSystem" => crate::intl::is_unicode_locale_identifier_type(value),
        "hourCycle" => matches!(value, "h11" | "h12" | "h23" | "h24"),
        "timeZone" => crate::intl_date_time_format::DateTimeFormat::new(
            &[],
            crate::intl_date_time_format::Options {
                time_zone: Some(value),
                ..Default::default()
            },
        )
        .is_ok(),
        "month" => matches!(value, "numeric" | "2-digit" | "long" | "short" | "narrow"),
        "weekday" | "era" | "dayPeriod" => matches!(value, "long" | "short" | "narrow"),
        "year" | "day" | "hour" | "minute" | "second" => matches!(value, "numeric" | "2-digit"),
        "timeZoneName" => matches!(
            value,
            "long" | "short" | "shortOffset" | "longOffset" | "shortGeneric" | "longGeneric"
        ),
        "formatMatcher" => matches!(value, "basic" | "best fit"),
        "dateStyle" | "timeStyle" => matches!(value, "full" | "long" | "medium" | "short"),
        _ => false,
    }
}

#[cfg(not(feature = "system-icu"))]
impl PartialDate {
    /// ISO partial fields have no time zone conversion and the reference
    /// component must not leak into the formatted result.
    pub(crate) fn format_locale(
        self,
        tag: &str,
        options: &std::collections::HashMap<&str, String>,
    ) -> Result<String, TemporalError> {
        let locale = crate::intl::Locale::new(tag, Default::default())
            .map_err(|_| TemporalError::range("Invalid locale"))?;
        let calendar = options
            .get("calendar")
            .cloned()
            .or_else(|| locale.calendar());
        let has_components = LOCALE_OPTIONS[5..16]
            .iter()
            .any(|k| options.contains_key(k));
        if options.contains_key("timeStyle")
            || (has_components && options.contains_key("dateStyle"))
        {
            return Err(TemporalError::type_error(
                "incompatible DateTimeFormat style and components",
            ));
        }
        if self.iso.calendar != CalendarId::Iso8601
            || !calendar.is_some_and(|c| c.eq_ignore_ascii_case("iso8601"))
        {
            return Err(TemporalError::range(
                "Temporal object's calendar does not match DateTimeFormat calendar",
            ));
        }
        // Era and timeZoneName do not disable date defaults.
        let explicit = LOCALE_OPTIONS[5..15]
            .iter()
            .any(|&k| k != "era" && options.contains_key(k));
        let ym = self.kind == PartialKind::YearMonth;
        let key = if ym { "year" } else { "day" };
        let component = options.get(key).map(String::as_str);
        let month = match options.get("dateStyle").map(String::as_str) {
            Some("medium" | "long" | "full") => Some("long"),
            _ => options.get("month").map(String::as_str),
        };
        let textual = matches!(month, Some("long" | "short" | "narrow"));
        let paired = !explicit || component.is_some();
        if explicit && component.is_none() && month.is_none() {
            return Err(TemporalError::type_error(
                "DateTimeFormat has no fields applicable to this Temporal type",
            ));
        }
        let mut parts = Vec::new();
        if paired {
            let n = if ym {
                // DateTimeFormat uses year of era, unlike ISO serialization.
                if self.iso.year <= 0 {
                    1 - self.iso.year
                } else {
                    self.iso.year
                }
            } else {
                self.iso.day.into()
            };
            let value = if component == Some("2-digit") {
                format!("{:02}", n.rem_euclid(100))
            } else if !ym && !textual && (!explicit || month.is_some()) {
                format!("{n:02}")
            } else {
                n.to_string()
            };
            parts.push(value);
        }
        if !explicit || month.is_some() {
            let n = self.iso.month;
            let text = if month == Some("numeric") && component.is_none() {
                n.to_string()
            } else if month == Some("long") || (month == Some("short") && paired) {
                // In the pinned ICU data the ISO wide month symbol is empty.
                // A paired MMM skeleton also resolves to the wide pattern.
                // Keep surrounding literals even when the symbol is absent.
                String::new()
            } else if textual {
                use crate::intl_date_time_format::{DateTimeFormat, Month, Options};
                let style = Month::Short;
                let fmt = DateTimeFormat::new(
                    &[tag.into()],
                    Options {
                        time_zone: Some("UTC"),
                        month: Some(style),
                        ..Default::default()
                    },
                )
                .map_err(|_| TemporalError::range("invalid date formatter"))?;
                let ms = crate::calendar::date_to_days_from_1970(1972, i32::from(n) - 1, 1)
                    * 86_400_000.0;
                let formatted = fmt.format(ms);
                let word = formatted.split_whitespace().next().unwrap_or_default();
                if month == Some("narrow") {
                    word.chars().take(1).collect()
                } else {
                    word.to_owned()
                }
            } else {
                format!("{n:02}")
            };
            if ym {
                parts.push(text)
            } else {
                parts.insert(0, text)
            }
        }
        let text = parts.join(if textual { " " } else { "-" });
        let numbering = options
            .get("numberingSystem")
            .cloned()
            .or_else(|| locale.numbering_system());
        let zero = match numbering.as_deref() {
            Some("arab") => '٠',
            Some("arabext") => '۰',
            Some("deva") => '०',
            Some("beng") => '০',
            None if tag.starts_with("ar-EG") => '٠',
            None if locale.language() == "fa" => '۰',
            _ => return Ok(text),
        };
        Ok(text
            .chars()
            .map(|c| {
                c.to_digit(10)
                    .and_then(|n| char::from_u32(zero as u32 + n))
                    .unwrap_or(c)
            })
            .collect())
    }
}
